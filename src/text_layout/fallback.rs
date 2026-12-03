use std::ops::Range;

use rustybuzz::{Face, Language};
use unicode_bidi::BidiInfo;
use unicode_script::{Script, UnicodeScript};
use unicode_segmentation::UnicodeSegmentation;

use crate::{
    WpsError,
    float_layout::{PlacedFloat, wrap_line},
};

use super::{KinsokuRules, TextDirection, invalid, shape_run, trim_line_end, visual_script_ranges};

/// One caller-supplied font file and face index for the fallback order.
#[derive(Clone, Copy)]
pub struct ShapingFont<'a> {
    pub data: &'a [u8],
    pub face_index: u32,
}

/// Shaped glyph coordinates in EMU. Cluster is a byte offset into the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScaledGlyph {
    pub id: u32,
    pub cluster: usize,
    pub x_advance: i64,
    pub y_advance: i64,
    pub x_offset: i64,
    pub y_offset: i64,
}

/// A visual run and its font's index in the supplied stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScaledRun {
    pub bytes: Range<usize>,
    pub direction: TextDirection,
    pub font: usize,
    pub glyphs: Vec<ScaledGlyph>,
}

/// A single measured line with all dimensions normalized to EMU.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MeasuredText {
    pub advance: i64,
    pub ascent: i64,
    pub descent: i64,
    pub runs: Vec<ScaledRun>,
}

/// A measured prefix and the source extent selected for the line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FittedText {
    pub consumed: usize,
    pub overflow: bool,
    pub text: MeasuredText,
}

/// Text fitted into one available interval, positioned in page EMU.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrappedTextFragment {
    pub interval: Range<i64>,
    pub left: i64,
    pub text: MeasuredText,
}

/// One horizontal line band after object exclusions have been applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrappedTextLine {
    /// UTF-8 byte count consumed. Zero lets the caller try a later line band.
    pub consumed: usize,
    pub fragments: Vec<WrappedTextFragment>,
}

/// An ordered set of font faces for one direction and language.
pub struct FontStack<'a> {
    faces: Vec<Face<'a>>,
    direction: TextDirection,
    language: Option<Language>,
}

impl<'a> FontStack<'a> {
    pub(super) fn vertical(&self) -> bool {
        self.direction == TextDirection::TopToBottom
    }

    pub(super) fn primary_center(&self, em_emu: i64) -> Result<i64, WpsError> {
        let face = &self.faces[0];
        let middle = (i64::from(face.ascender()) + i64::from(face.descender())) / 2;
        i64::try_from(i128::from(middle) * i128::from(em_emu) / i128::from(face.units_per_em()))
            .map_err(|_| invalid("font metric exceeds EMU range"))
    }

    /// Parse a list of OpenType/TrueType faces in primary-to-fallback order.
    /// # Errors
    /// Returns an error for an empty stack, invalid face or language.
    pub fn new(
        fonts: &[ShapingFont<'a>],
        direction: TextDirection,
        language: Option<&str>,
    ) -> Result<Self, WpsError> {
        if fonts.is_empty() {
            return Err(invalid("empty shaping font stack"));
        }
        let faces = fonts
            .iter()
            .map(|font| {
                Face::from_slice(font.data, font.face_index)
                    .ok_or_else(|| invalid("invalid shaping font"))
            })
            .collect::<Result<_, _>>()?;
        let language = language
            .map(str::parse::<Language>)
            .transpose()
            .map_err(|_| invalid("invalid shaping language"))?;
        Ok(Self {
            faces,
            direction,
            language,
        })
    }

    /// Shape a line with fallback at grapheme boundaries. Adjacent clusters
    /// using the same font are shaped together.
    /// # Errors
    /// Returns an error for an invalid em size or overflowing metrics.
    pub fn shape(&self, text: &str, em_emu: i64) -> Result<MeasuredText, WpsError> {
        self.shape_direction(text, em_emu, self.direction)
    }

    fn shape_direction(
        &self,
        text: &str,
        em_emu: i64,
        direction: TextDirection,
    ) -> Result<MeasuredText, WpsError> {
        if em_emu <= 0 {
            return Err(invalid("invalid em size"));
        }
        let mut output = MeasuredText::default();
        for (range, direction) in visual_script_ranges(text, direction) {
            let ranges = self.fallback_ranges(text, range);
            let rtl = direction == TextDirection::RightToLeft;
            for i in 0..ranges.len() {
                let (range, font) = &ranges[if rtl { ranges.len() - 1 - i } else { i }];
                let face = &self.faces[*font];
                let run = shape_run(text, range.clone(), direction, self.language.as_ref(), face);
                let em = i128::from(em_emu);
                let units = i128::from(run.units_per_em);
                let scale = |metric: i32| {
                    i64::try_from(i128::from(metric) * em / units)
                        .map_err(|_| invalid("font metric exceeds EMU range"))
                };
                output.ascent = output.ascent.max(scale(i32::from(face.ascender()))?);
                output.descent = output.descent.max(scale(-i32::from(face.descender()))?);
                let mut glyphs = Vec::with_capacity(run.glyphs.len());
                for glyph in run.glyphs {
                    let glyph = ScaledGlyph {
                        id: glyph.id,
                        cluster: glyph.cluster,
                        x_advance: scale(glyph.x_advance)?,
                        y_advance: scale(glyph.y_advance)?,
                        x_offset: scale(glyph.x_offset)?,
                        y_offset: scale(glyph.y_offset)?,
                    };
                    output.advance =
                        output
                            .advance
                            .saturating_add(if direction == TextDirection::TopToBottom {
                                glyph.y_advance
                            } else {
                                glyph.x_advance
                            });
                    glyphs.push(glyph);
                }
                output.runs.push(ScaledRun {
                    bytes: run.bytes,
                    direction,
                    font: *font,
                    glyphs,
                });
            }
        }
        output.advance = output.advance.saturating_abs();
        Ok(output)
    }

    /// Fit one line to an EMU interval using the supplied prohibition rules.
    /// # Errors
    /// Returns an error for invalid dimensions or overflowing glyph metrics.
    pub fn fit_line(
        &self,
        text: &str,
        em_emu: i64,
        available: i64,
        rules: KinsokuRules<'_>,
    ) -> Result<FittedText, WpsError> {
        self.fit_direction(text, em_emu, available, rules, self.direction)
    }

    fn fit_direction(
        &self,
        text: &str,
        em_emu: i64,
        available: i64,
        rules: KinsokuRules<'_>,
        direction: TextDirection,
    ) -> Result<FittedText, WpsError> {
        if em_emu <= 0 || available < 0 {
            return Err(invalid("invalid line measurements"));
        }
        let mut chosen = FittedText {
            consumed: 0,
            overflow: false,
            text: MeasuredText::default(),
        };
        for point in super::asian::constrained_breaks(text, rules) {
            let line =
                self.shape_direction(trim_line_end(&text[..point.byte]), em_emu, direction)?;
            let overflow = line.advance > available;
            if overflow && chosen.consumed != 0 {
                break;
            }
            chosen = FittedText {
                consumed: point.byte,
                overflow,
                text: line,
            };
            if point.mandatory || overflow {
                break;
            }
        }
        Ok(chosen)
    }

    /// Fit one horizontal line across the intervals left by placed objects.
    /// The caller supplies the measured vertical band and can advance to a
    /// lower band when no legal prefix fits.
    /// # Errors
    /// Returns an error for invalid geometry, a vertical stack or glyph metrics
    /// that cannot be represented in EMU.
    pub fn fit_wrapped_line(
        &self,
        text: &str,
        em_emu: i64,
        column: Range<i64>,
        band: Range<i64>,
        objects: &[PlacedFloat],
        rules: KinsokuRules<'_>,
    ) -> Result<WrappedTextLine, WpsError> {
        if self.vertical() || em_emu <= 0 || column.is_empty() || band.is_empty() {
            return Err(invalid("invalid horizontal line band"));
        }
        let direction = match self.direction {
            TextDirection::Auto => {
                let bidi = BidiInfo::new(text, None);
                if bidi
                    .paragraphs
                    .first()
                    .is_some_and(|para| para.level.is_rtl())
                {
                    TextDirection::RightToLeft
                } else {
                    TextDirection::LeftToRight
                }
            }
            direction => direction,
        };
        let rtl = direction == TextDirection::RightToLeft;
        let mut spans = wrap_line(column, band, objects);
        if rtl {
            spans.reverse();
        }
        let mut line = WrappedTextLine {
            consumed: 0,
            fragments: Vec::new(),
        };
        for interval in spans {
            let source_offset = line.consumed;
            let source = &text[source_offset..];
            if source.is_empty() {
                break;
            }
            let width = interval
                .end
                .checked_sub(interval.start)
                .ok_or_else(|| invalid("line interval exceeds EMU range"))?;
            let mut fitted = self.fit_direction(source, em_emu, width, rules, direction)?;
            if fitted.consumed == 0 || fitted.overflow {
                continue;
            }
            for run in &mut fitted.text.runs {
                run.bytes.start += source_offset;
                run.bytes.end += source_offset;
                for glyph in &mut run.glyphs {
                    glyph.cluster += source_offset;
                }
            }
            line.consumed += fitted.consumed;
            let left = if rtl {
                interval.end - fitted.text.advance
            } else {
                interval.start
            };
            line.fragments.push(WrappedTextFragment {
                interval,
                left,
                text: fitted.text,
            });
            let prefix = &source[..fitted.consumed];
            if prefix.len() != trim_line_end(prefix).len() {
                break;
            }
        }
        Ok(line)
    }

    fn fallback_ranges(&self, text: &str, range: Range<usize>) -> Vec<(Range<usize>, usize)> {
        let slice = &text[range.clone()];
        if self.faces.len() == 1 {
            return vec![(range, 0)];
        }
        // Keep joining scripts in one face where possible.
        if slice.chars().any(|ch| {
            matches!(
                ch.script(),
                Script::Arabic | Script::Syriac | Script::Mongolian | Script::Nko
            )
        }) && let Some(font) = self
            .faces
            .iter()
            .position(|face| covers(face, slice, false))
        {
            return vec![(range, font)];
        }

        let mut ranges: Vec<(Range<usize>, usize)> = Vec::new();
        for (offset, cluster) in slice.grapheme_indices(true) {
            let start = range.start + offset;
            let end = start + cluster.len();
            let font = self
                .faces
                .iter()
                .position(|face| covers(face, cluster, true))
                .or_else(|| {
                    self.faces
                        .iter()
                        .position(|face| covers(face, cluster, false))
                })
                .unwrap_or_else(|| {
                    cluster
                        .chars()
                        .find(|ch| visible(*ch))
                        .and_then(|ch| {
                            self.faces
                                .iter()
                                .position(|face| face.glyph_index(ch).is_some())
                        })
                        .unwrap_or(0)
                });
            if let Some((range, previous)) = ranges.last_mut()
                && *previous == font
            {
                range.end = end;
            } else {
                ranges.push((start..end, font));
            }
        }
        ranges
    }
}

fn covers(face: &Face<'_>, cluster: &str, require_variants: bool) -> bool {
    let mut base = None;
    for ch in cluster.chars() {
        if variation_selector(ch) {
            if require_variants
                && base.is_some_and(|ch0| face.glyph_variation_index(ch0, ch).is_none())
            {
                return false;
            }
        } else if visible(ch) {
            if face.glyph_index(ch).is_none() {
                return false;
            }
            base = Some(ch);
        }
    }
    true
}

fn visible(ch: char) -> bool {
    !ch.is_control()
        && !variation_selector(ch)
        && !matches!(ch, '\u{00ad}' | '\u{034f}' | '\u{061c}' | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e0020}'..='\u{e007f}')
}

fn variation_selector(ch: char) -> bool {
    matches!(ch, '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}')
}
