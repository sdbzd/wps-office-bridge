//! Font shaping, Unicode line breaks, and stored East Asian text directives.

use std::ops::Range;

use roxmltree::Document;
use rustybuzz::{Direction, Face, UnicodeBuffer};
use unicode_bidi::{BidiInfo, Level};
use unicode_linebreak::BreakOpportunity;
use unicode_script::{Script, UnicodeScript};

use crate::format::xml_text;
use crate::word_xml::{WORD_NAMESPACES, child, value};
use crate::{EffectiveRun, OoxmlWriter, WpsError, WpsFormatError};

mod asian;
mod binary_typography;
mod fallback;
mod inline;
pub use asian::{
    BinaryKinsoku, BinaryParagraphTypography, KinsokuRules, line_breaks_with_kinsoku,
};
pub use binary_typography::{
    BinaryDocumentTypography, BinaryGridPunctuationCompatibility, BinaryPunctuationCompression,
};
pub use fallback::{
    FittedText, FontStack, MeasuredText, ScaledGlyph, ScaledRun, ShapingFont, WrappedTextFragment,
    WrappedTextLine,
};
pub use inline::{
    InlineComposite, InlineText, RubyAlignment, RubyMetrics, WarichuBrackets, layout_ruby,
    layout_warichu,
};

/// The requested base direction of a line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TextDirection {
    #[default]
    Auto,
    LeftToRight,
    RightToLeft,
    TopToBottom,
}

/// An allowed or forced line break at an original UTF-8 byte offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextBreak {
    pub byte: usize,
    pub mandatory: bool,
}

/// A glyph positioned in the font's design units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShapedGlyph {
    /// Font glyph ID, with zero indicating a missing character.
    pub id: u32,
    /// UTF-8 byte offset of the first input byte of the cluster.
    pub cluster: usize,
    pub x_advance: i32,
    pub y_advance: i32,
    pub x_offset: i32,
    pub y_offset: i32,
}

/// A shaped script run. Shape results are returned in visual line order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShapedRun {
    pub bytes: Range<usize>,
    pub direction: TextDirection,
    pub units_per_em: u16,
    pub glyphs: Vec<ShapedGlyph>,
}

/// One line fitted to a single available interval.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FittedLine {
    /// Input bytes consumed, including a terminating hard-break character.
    pub consumed: usize,
    /// Advance in the font's design units along the line direction.
    pub advance: i64,
    /// True if the first unbreakable segment exceeds the available interval.
    pub overflow: bool,
    pub runs: Vec<ShapedRun>,
}

/// The effective OOXML run properties needed to select complex text layout.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ComplexTextProperties {
    pub right_to_left: bool,
    pub use_complex_script_font: bool,
    pub vertical: bool,
    pub vertical_compressed: bool,
    pub combine: bool,
    pub combine_brackets: Option<String>,
    pub combine_id: Option<String>,
}

/// A ruby annotation with its stored annotation and base text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RubyAnnotation {
    pub xml_range: Range<usize>,
    pub base: String,
    pub annotation: String,
    pub alignment: Option<String>,
    pub annotation_half_points: Option<u32>,
    pub base_half_points: Option<u32>,
    pub raise_half_points: Option<u32>,
    pub language: Option<String>,
}

impl EffectiveRun {
    /// Get inherited right-to-left and East Asian run layout options.
    #[must_use]
    pub fn complex_text(&self) -> ComplexTextProperties {
        let property = |name| self.properties.get(name);
        let is_on = |name| property(name).is_some_and(|node| node.attribute("val").is_none_or(on));
        let east = |key| property("eastAsianLayout").and_then(|node| node.attribute(key));
        ComplexTextProperties {
            right_to_left: is_on("rtl"),
            use_complex_script_font: is_on("cs") || is_on("rtl"),
            vertical: east("vert").is_some_and(on),
            vertical_compressed: east("vertCompress").is_some_and(on),
            combine: east("combine").is_some_and(on),
            combine_brackets: east("combineBrackets").map(str::to_owned),
            combine_id: east("id").map(str::to_owned),
        }
    }
}

impl OoxmlWriter<'_> {
    /// Read ruby annotations from the given WordprocessingML story. Existing
    /// run properties remain available in the source and formatting APIs.
    ///
    /// # Errors
    /// Returns an error when the story or its ruby structure is unreadable.
    pub fn read_ruby_annotations(&self, story: &str) -> Result<Vec<RubyAnnotation>, WpsError> {
        let bytes = self.read_part(story)?;
        let xml = xml_text(&bytes)?;
        let doc = Document::parse(&xml).map_err(|error| invalid(error.to_string()))?;
        let ns = doc
            .root_element()
            .tag_name()
            .namespace()
            .filter(|ns| WORD_NAMESPACES.contains(ns))
            .ok_or_else(|| invalid("expected a WordprocessingML story"))?;
        let mut list = Vec::new();
        for ruby in doc
            .descendants()
            .filter(|node| node.has_tag_name((ns, "ruby")))
        {
            let content = |name| {
                let element =
                    child(ruby, ns, name).ok_or_else(|| invalid("incomplete ruby annotation"))?;
                Ok::<_, WpsError>(
                    element
                        .descendants()
                        .filter(|node| node.has_tag_name((ns, "t")))
                        .filter_map(|node| node.text())
                        .collect::<String>(),
                )
            };
            let properties = child(ruby, ns, "rubyPr");
            let field = |name| properties.and_then(|node| value(node, ns, name));
            let measure = |name| field(name).and_then(|raw| raw.parse().ok());
            list.push(RubyAnnotation {
                xml_range: ruby.range(),
                base: content("rubyBase")?,
                annotation: content("rt")?,
                alignment: field("rubyAlign").map(str::to_owned),
                annotation_half_points: measure("hps"),
                base_half_points: measure("hpsBaseText"),
                raise_half_points: measure("hpsRaise"),
                language: field("lid").map(str::to_owned),
            });
        }
        Ok(list)
    }
}

/// Get Unicode line-break opportunities. The caller can additionally apply
/// WordprocessingML kinsoku and hyphenation settings before choosing breaks.
#[must_use]
pub fn line_breaks(text: &str) -> Vec<TextBreak> {
    break_positions(text).collect()
}

fn break_positions(text: &str) -> impl Iterator<Item = TextBreak> + '_ {
    unicode_linebreak::linebreaks(text).map(|(byte, chance)| TextBreak {
        byte,
        mandatory: chance == BreakOpportunity::Mandatory,
    })
}

/// Shape text into one line using the supplied OpenType or TrueType font.
/// Bidi reordering and script segmentation happen before shaping. Invoke this
/// on the selected line after wrapping, since joining can change at line ends.
/// Top-to-bottom selects the font's vertical glyph forms and advances.
///
/// # Errors
/// Returns an error for an invalid font or language identifier.
pub fn shape_line(
    text: &str,
    font: &[u8],
    face_index: u32,
    direction: TextDirection,
    language: Option<&str>,
) -> Result<Vec<ShapedRun>, WpsError> {
    let shaper = LineShaper::new(font, face_index, direction, language)?;
    Ok(shaper.shape(text))
}

/// Fit the longest initial breakable text that fits the available advance.
/// Width is expressed in font design units. A long unbreakable segment is
/// returned as overflow so the caller can move it or apply emergency wrapping.
///
/// # Errors
/// Returns an error for an invalid font, language, or negative width.
pub fn fit_line(
    text: &str,
    font: &[u8],
    face_index: u32,
    direction: TextDirection,
    language: Option<&str>,
    available: i64,
) -> Result<FittedLine, WpsError> {
    if available < 0 {
        return Err(invalid("negative line width"));
    }
    let shaper = LineShaper::new(font, face_index, direction, language)?;
    let mut chosen = None;
    for (consumed, opportunity) in unicode_linebreak::linebreaks(text) {
        let line = trim_line_end(&text[..consumed]);
        let runs = shaper.shape(line);
        let advance = runs
            .iter()
            .flat_map(|run| &run.glyphs)
            .map(|glyph| {
                if direction == TextDirection::TopToBottom {
                    i64::from(glyph.y_advance)
                } else {
                    i64::from(glyph.x_advance)
                }
            })
            .fold(0i64, i64::saturating_add)
            .saturating_abs();
        if advance > available && chosen.is_some() {
            break;
        }
        let overflow = advance > available;
        chosen = Some(FittedLine {
            consumed,
            advance,
            overflow,
            runs,
        });
        if overflow || opportunity == BreakOpportunity::Mandatory {
            break;
        }
    }
    Ok(chosen.unwrap_or(FittedLine {
        consumed: 0,
        advance: 0,
        overflow: false,
        runs: Vec::new(),
    }))
}

struct LineShaper<'a> {
    face: Face<'a>,
    language: Option<rustybuzz::Language>,
    direction: TextDirection,
}

impl<'a> LineShaper<'a> {
    fn new(
        font: &'a [u8],
        face_index: u32,
        direction: TextDirection,
        language: Option<&str>,
    ) -> Result<Self, WpsError> {
        let face =
            Face::from_slice(font, face_index).ok_or_else(|| invalid("invalid shaping font"))?;
        let language = language
            .map(str::parse::<rustybuzz::Language>)
            .transpose()
            .map_err(|_| invalid("invalid shaping language"))?;
        Ok(Self {
            face,
            language,
            direction,
        })
    }

    fn shape(&self, text: &str) -> Vec<ShapedRun> {
        visual_script_ranges(text, self.direction)
            .into_iter()
            .map(|(range, direction)| {
                shape_run(text, range, direction, self.language.as_ref(), &self.face)
            })
            .collect()
    }
}

fn visual_script_ranges(
    text: &str,
    direction: TextDirection,
) -> Vec<(Range<usize>, TextDirection)> {
    if direction == TextDirection::TopToBottom {
        return script_ranges(text, 0..text.len())
            .into_iter()
            .map(|range| (range, direction))
            .collect();
    }
    let base = match direction {
        TextDirection::LeftToRight => Some(Level::ltr()),
        TextDirection::RightToLeft => Some(Level::rtl()),
        _ => None,
    };
    let bidi = BidiInfo::new(text, base);
    let mut runs = Vec::new();
    for paragraph in &bidi.paragraphs {
        let (levels, visual) = bidi.visual_runs(paragraph, paragraph.range.clone());
        for range in visual {
            if range.is_empty() {
                continue;
            }
            let rtl = levels[range.start].is_rtl();
            let direction = if rtl {
                TextDirection::RightToLeft
            } else {
                TextDirection::LeftToRight
            };
            let mut scripts = script_ranges(text, range);
            if rtl {
                scripts.reverse();
            }
            runs.extend(scripts.into_iter().map(|range| (range, direction)));
        }
    }
    runs
}

fn script_ranges(text: &str, bytes: Range<usize>) -> Vec<Range<usize>> {
    let mut current = None;
    let mut start = bytes.start;
    let mut ranges = Vec::new();
    for (offset, ch) in text[bytes.clone()].char_indices() {
        let script = ch.script();
        if matches!(script, Script::Inherited | Script::Common | Script::Unknown) {
            continue;
        }
        if current.is_some_and(|previous| previous != script) {
            ranges.push(start..bytes.start + offset);
            start = bytes.start + offset;
        }
        current = Some(script);
    }
    if start < bytes.end {
        ranges.push(start..bytes.end);
    }
    ranges
}

fn shape_run(
    text: &str,
    bytes: Range<usize>,
    direction: TextDirection,
    language: Option<&rustybuzz::Language>,
    face: &Face<'_>,
) -> ShapedRun {
    let mut buffer = UnicodeBuffer::new();
    buffer.push_str(&text[bytes.clone()]);
    buffer.set_direction(match direction {
        TextDirection::RightToLeft => Direction::RightToLeft,
        TextDirection::TopToBottom => Direction::TopToBottom,
        _ => Direction::LeftToRight,
    });
    if let Some(language) = language {
        buffer.set_language(language.clone());
    }
    buffer.guess_segment_properties();
    let output = rustybuzz::shape(face, &[], buffer);
    let glyphs = output
        .glyph_infos()
        .iter()
        .zip(output.glyph_positions())
        .map(|(glyph, position)| ShapedGlyph {
            id: glyph.glyph_id,
            cluster: bytes.start + glyph.cluster as usize,
            x_advance: position.x_advance,
            y_advance: position.y_advance,
            x_offset: position.x_offset,
            y_offset: position.y_offset,
        })
        .collect();
    ShapedRun {
        bytes,
        direction,
        units_per_em: face.units_per_em() as u16,
        glyphs,
    }
}

fn trim_line_end(text: &str) -> &str {
    text.trim_end_matches([
        '\u{b}', '\n', '\r', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}',
    ])
}

fn on(value: &str) -> bool {
    matches!(value, "1" | "true" | "on")
}

fn invalid(message: impl Into<String>) -> WpsError {
    WpsFormatError::Inconsistent(message.into()).into()
}
