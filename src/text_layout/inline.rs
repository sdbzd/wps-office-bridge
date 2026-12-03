use unicode_segmentation::UnicodeSegmentation;

use crate::{BinaryRubyAnnotation, WpsError};

use super::{
    FontStack, KinsokuRules, MeasuredText, TextDirection, invalid, line_breaks_with_kinsoku,
};

/// Position of the shorter ruby line within the shared inline advance.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RubyAlignment {
    Left,
    #[default]
    Center,
    Right,
    DistributeLetter,
    DistributeSpace,
}

impl RubyAlignment {
    /// Interpret a ruby alignment token read from a Writer file.
    #[must_use]
    pub fn from_token(token: &str) -> Self {
        match token {
            "left" => Self::Left,
            "right" => Self::Right,
            "distributeLetter" => Self::DistributeLetter,
            "distributeSpace" => Self::DistributeSpace,
            _ => Self::Center,
        }
    }
}

/// Ruby font sizes and baseline raise in EMU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RubyMetrics {
    pub base_em: i64,
    pub annotation_em: i64,
    pub raise: Option<i64>,
    pub alignment: RubyAlignment,
}

impl RubyMetrics {
    /// Map a binary EQ annotation onto a measured base size.
    #[must_use]
    pub fn from_binary(ruby: &BinaryRubyAnnotation, base_em: i64) -> Self {
        Self {
            base_em,
            annotation_em: ruby
                .annotation_half_points
                .map_or(base_em / 2, |size| i64::from(size) * 6350),
            raise: Some(i64::from(ruby.raise_points) * 12700),
            alignment: ruby
                .alignment
                .as_deref()
                .map_or(RubyAlignment::Center, RubyAlignment::from_token),
        }
    }
}

/// A line of glyphs within a composite text object, positioned at its baseline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineText {
    /// Offset along the line, in EMU.
    pub inline_offset: i64,
    /// Offset above a horizontal baseline or to the right of a vertical baseline.
    pub cross_offset: i64,
    pub text: MeasuredText,
}

/// Ruby or two-line text measured as one unbreakable inline unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineComposite {
    pub advance: i64,
    pub ascent: i64,
    pub descent: i64,
    pub parts: Vec<InlineText>,
}

impl InlineComposite {
    fn new(advance: i64, parts: Vec<InlineText>) -> Self {
        let ascent = parts
            .iter()
            .map(|part| part.cross_offset.saturating_add(part.text.ascent))
            .fold(0, i64::max);
        let descent = parts
            .iter()
            .map(|part| part.text.descent.saturating_sub(part.cross_offset))
            .fold(0, i64::max);
        Self {
            advance,
            ascent,
            descent,
            parts,
        }
    }
}

/// Measure and position the base and annotation in that order. Each part keeps
/// its own UTF-8 cluster coordinates. The caller supplies the two font stacks.
/// # Errors
/// Returns an error for incompatible directions, invalid text or font metrics.
pub fn layout_ruby(
    base: &str,
    annotation: &str,
    base_fonts: &FontStack<'_>,
    annotation_fonts: &FontStack<'_>,
    metrics: RubyMetrics,
) -> Result<InlineComposite, WpsError> {
    if base_fonts.vertical() != annotation_fonts.vertical() {
        return Err(invalid("ruby requires a shared line orientation"));
    }
    validate_inline(base)?;
    validate_inline(annotation)?;
    let mut base = base_fonts.shape(base, metrics.base_em)?;
    let mut annotation = annotation_fonts.shape(annotation, metrics.annotation_em)?;
    let advance = base.advance.max(annotation.advance);
    let base_offset = align_ruby(&mut base, advance, metrics.alignment);
    let annotation_offset = align_ruby(&mut annotation, advance, metrics.alignment);
    let baseline = metrics
        .raise
        .unwrap_or_else(|| base.ascent.saturating_add(annotation.descent));
    Ok(InlineComposite::new(
        advance,
        vec![
            InlineText {
                inline_offset: base_offset,
                cross_offset: 0,
                text: base,
            },
            InlineText {
                inline_offset: annotation_offset,
                cross_offset: baseline,
                text: annotation,
            },
        ],
    ))
}

fn align_ruby(text: &mut MeasuredText, target: i64, align: RubyAlignment) -> i64 {
    let free = target - text.advance;
    if free == 0 {
        return 0;
    }
    match align {
        RubyAlignment::Left => 0,
        RubyAlignment::Right => free,
        RubyAlignment::Center => free / 2,
        RubyAlignment::DistributeLetter | RubyAlignment::DistributeSpace => {
            // Put additional advance after clusters, keeping joined glyphs together.
            let mut ends = Vec::new();
            let mut previous = None;
            for (run_index, run) in text.runs.iter().enumerate() {
                for (glyph_index, glyph) in run.glyphs.iter().enumerate() {
                    if let Some((cluster, index)) = previous
                        && cluster != glyph.cluster
                    {
                        ends.push(index);
                    }
                    previous = Some((glyph.cluster, (run_index, glyph_index)));
                }
            }
            if ends.is_empty() {
                return free / 2;
            }
            let extra_edges = align == RubyAlignment::DistributeSpace;
            let intervals = ends.len() as i128 + i128::from(extra_edges);
            let mut distributed = 0i64;
            for (index, (run, glyph)) in ends.into_iter().enumerate() {
                let edge = (i128::from(free) * (index as i128 + 1) / intervals) as i64;
                let gap = edge - distributed;
                let run = &mut text.runs[run];
                if run.direction == TextDirection::TopToBottom {
                    run.glyphs[glyph].y_advance = run.glyphs[glyph].y_advance.saturating_sub(gap);
                } else {
                    run.glyphs[glyph].x_advance = run.glyphs[glyph].x_advance.saturating_add(gap);
                }
                distributed = edge;
            }
            text.advance += distributed;
            (free - distributed) / 2
        }
    }
}

/// Bracket options for placing two sub-lines within one regular line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum WarichuBrackets {
    #[default]
    None,
    Round,
    Square,
    Angle,
    Curly,
}

impl WarichuBrackets {
    pub(super) fn from_binary(value: u16) -> Option<Self> {
        match value {
            0 => Some(Self::None),
            1 => Some(Self::Round),
            2 => Some(Self::Square),
            3 => Some(Self::Angle),
            4 => Some(Self::Curly),
            _ => None,
        }
    }

    pub(super) fn token(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Round => "round",
            Self::Square => "square",
            Self::Angle => "angle",
            Self::Curly => "curly",
        }
    }

    /// Interpret the bracket token read from binary or OOXML run properties.
    #[must_use]
    pub fn from_token(token: &str) -> Self {
        match token {
            "round" => Self::Round,
            "square" => Self::Square,
            "angle" => Self::Angle,
            "curly" => Self::Curly,
            _ => Self::None,
        }
    }

    fn pair(self) -> Option<[&'static str; 2]> {
        match self {
            Self::None => None,
            Self::Round => Some(["(", ")"]),
            Self::Square => Some(["[", "]"]),
            Self::Angle => Some(["<", ">"]),
            Self::Curly => Some(["{", "}"]),
        }
    }
}

/// Measure double-line East Asian text at half the containing line's em size.
/// The nearest permitted boundary to the middle is used when one exists.
/// Parts are the first and second source sub-lines, then optional brackets.
/// The sub-line cluster offsets are relative to the original source text.
/// # Errors
/// Returns an error for invalid font metrics, size or inline text.
pub fn layout_warichu(
    text: &str,
    fonts: &FontStack<'_>,
    em_emu: i64,
    brackets: WarichuBrackets,
    rules: KinsokuRules<'_>,
) -> Result<InlineComposite, WpsError> {
    validate_inline(text)?;
    let boundaries: Vec<_> = text
        .grapheme_indices(true)
        .map(|(offset, _)| offset)
        .skip(1)
        .collect();
    let breaks = line_breaks_with_kinsoku(text, rules);
    let middle = boundaries.len() / 2;
    let nearest = |respect_rules: bool| {
        boundaries
            .iter()
            .enumerate()
            .filter(|&(_, offset)| {
                !respect_rules
                    || breaks
                        .binary_search_by_key(offset, |point| point.byte)
                        .is_ok()
            })
            .min_by_key(|&(i, _)| i.abs_diff(middle))
            .map(|(_, &byte)| byte)
    };
    let split = nearest(true)
        .or_else(|| nearest(false))
        .unwrap_or(text.len());
    let top = fonts.shape(&text[..split], em_emu / 2)?;
    let mut bottom = fonts.shape(&text[split..], em_emu / 2)?;
    for run in &mut bottom.runs {
        run.bytes.start += split;
        run.bytes.end += split;
        for glyph in &mut run.glyphs {
            glyph.cluster += split;
        }
    }

    let primary_center = fonts.primary_center(em_emu)?;
    let bottom_baseline = -top.descent.saturating_add(bottom.ascent);
    let cross_center = top
        .ascent
        .saturating_add(bottom_baseline.saturating_sub(bottom.descent))
        / 2;
    let top_baseline = primary_center.saturating_sub(cross_center);
    let advance = top.advance.max(bottom.advance);
    let mut parts = vec![
        InlineText {
            inline_offset: (advance - top.advance) / 2,
            cross_offset: top_baseline,
            text: top,
        },
        InlineText {
            inline_offset: (advance - bottom.advance) / 2,
            cross_offset: top_baseline.saturating_add(bottom_baseline),
            text: bottom,
        },
    ];
    let mut total = advance;
    if let Some([open, close]) = brackets.pair() {
        let open = fonts.shape(open, em_emu)?;
        let close = fonts.shape(close, em_emu)?;
        for part in &mut parts {
            part.inline_offset = part.inline_offset.saturating_add(open.advance);
        }
        let closing = open.advance.saturating_add(advance);
        total = closing.saturating_add(close.advance);
        for (offset, text) in [(0, open), (closing, close)] {
            parts.push(InlineText {
                inline_offset: offset,
                cross_offset: primary_center.saturating_sub((text.ascent - text.descent) / 2),
                text,
            });
        }
    }
    Ok(InlineComposite::new(total, parts))
}

fn validate_inline(text: &str) -> Result<(), WpsError> {
    if text.is_empty()
        || text.contains([
            '\r', '\n', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}',
        ])
    {
        return Err(invalid("inline text must be a nonempty single line"));
    }
    Ok(())
}
