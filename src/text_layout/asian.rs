use unicode_segmentation::UnicodeSegmentation;

use crate::{BinaryFormatting, WpsDocument, WpsError};

use super::{ComplexTextProperties, TextBreak, WarichuBrackets, break_positions, invalid};

/// East Asian line-start and line-end prohibition sets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KinsokuRules<'a> {
    pub prohibited_start: &'a str,
    pub prohibited_end: &'a str,
    /// Keep adjoining em dashes and ellipses together, including across spaces.
    pub keep_chinese_pairs: bool,
}

impl KinsokuRules<'static> {
    /// Common punctuation restrictions for Simplified Chinese composition.
    #[must_use]
    pub const fn simplified_chinese() -> Self {
        Self {
            prohibited_start: "、。，．：；？！％）］｝〉》」』】〕〗〙〛’”…·～,.:;?!%)]}",
            prohibited_end: "（［｛〈《「『【〔〖〘〚‘“￥＄([{",
            keep_chinese_pairs: true,
        }
    }
}

/// Keep the mandatory breaks and remove optional breaks at prohibited edges.
#[must_use]
pub fn line_breaks_with_kinsoku(text: &str, rules: KinsokuRules<'_>) -> Vec<TextBreak> {
    constrained_breaks(text, rules).collect()
}

pub(super) fn constrained_breaks<'a>(
    text: &'a str,
    rules: KinsokuRules<'a>,
) -> impl Iterator<Item = TextBreak> + 'a {
    break_positions(text).filter(move |point| {
        if point.mandatory {
            return true;
        }
        // A trailing variation selector or combining mark is part of the
        // preceding grapheme, not a separate line-edge character. Test the
        // base character as well as the literal tail to keep custom rules
        // effective without dropping any previously prohibited edges.
        let before_text = text[..point.byte].trim_end_matches(is_inline_space);
        let before_tail = before_text.chars().next_back();
        let before = before_text
            .graphemes(true)
            .next_back()
            .and_then(|cluster| cluster.chars().next());
        let after = text[point.byte..]
            .trim_start_matches(is_inline_space)
            .chars()
            .next();
        let forbidden = before.is_some_and(|ch| rules.prohibited_end.contains(ch))
            || before_tail.is_some_and(|ch| rules.prohibited_end.contains(ch))
            || after.is_some_and(|ch| rules.prohibited_start.contains(ch));
        let paired =
            rules.keep_chinese_pairs && before == after && matches!(before, Some('—' | '…'));
        !(forbidden || paired)
    })
}

fn is_inline_space(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\u{3000}')
}

/// Custom line-breaking characters stored in a binary WPS document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryKinsoku {
    /// BCP 47 language corresponding to the stored East Asian language selector.
    pub language: &'static str,
    pub prohibited_start: String,
    pub prohibited_end: String,
}

impl BinaryKinsoku {
    /// Use the stored restrictions when the run's East Asian language matches.
    #[must_use]
    pub fn rules(&self) -> KinsokuRules<'_> {
        KinsokuRules {
            prohibited_start: &self.prohibited_start,
            prohibited_end: &self.prohibited_end,
            keep_chinese_pairs: matches!(self.language, "zh-CN" | "zh-TW"),
        }
    }
}

impl WpsDocument {
    /// Read the East Asian punctuation overrides in the binary DOP.
    /// # Errors
    /// Returns an error for an unreadable DOP or a malformed active override.
    pub fn read_binary_kinsoku(&self) -> Result<Option<BinaryKinsoku>, WpsError> {
        let Some(raw) = self.table_block(31)?.and_then(|dop| dop.get(90..)) else {
            return Ok(None);
        };
        let Some(flags) = raw.first_chunk::<2>().copied().map(u16::from_le_bytes) else {
            return Ok(None);
        };
        let language = match (flags >> 7) & 7 {
            0 => return Ok(None),
            1 => "ja-JP",
            2 => "zh-CN",
            3 => "ko-KR",
            4 => "zh-TW",
            _ => return Err(invalid("unknown DOP kinsoku language")),
        };
        let raw = raw
            .get(..310)
            .ok_or_else(|| invalid("truncated DOP typography"))?;
        let count = |at| usize::from(u16::from_le_bytes([raw[at], raw[at + 1]]));
        let read = |start: usize, count: usize, limit: usize| {
            if count > limit {
                return Err(invalid("invalid DOP kinsoku character count"));
            }
            let units: Vec<_> = raw[start..start + count * 2]
                .as_chunks::<2>()
                .0
                .iter()
                .copied()
                .map(u16::from_le_bytes)
                .collect();
            String::from_utf16(&units).map_err(|_| invalid("invalid UTF-16 in DOP typography"))
        };
        Ok(Some(BinaryKinsoku {
            language,
            prohibited_start: read(6, count(2), 100)?,
            prohibited_end: read(208, count(4), 50)?,
        }))
    }
}

/// Stored East Asian paragraph preferences in the composed binary formatting layers.
///
/// None denotes absence of a stored preference, not an explicit false value.
/// This does not apply defaults, a DOP language override, or any shaping/line fitting.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BinaryParagraphTypography {
    pub kinsoku: Option<bool>,
    /// When true, prefer moving an overflowing word intact rather than splitting it.
    pub word_wrap: Option<bool>,
    /// Allow punctuation to hang beyond the line end.
    pub overflow_punctuation: Option<bool>,
    /// Prefer tighter positioning of punctuation at the beginning of a line.
    pub compact_line_start_punctuation: Option<bool>,
    pub auto_space_latin: Option<bool>,
    pub auto_space_numbers: Option<bool>,
}

impl BinaryFormatting {
    /// Read the six distinct East Asian paragraph Bool8 preferences (MS-DOC §2.6.2).
    ///
    /// The last matching entry in the composed paragraph layer wins. Character
    /// and section properties are unrelated.
    ///
    /// # Errors
    /// Returns an error if an effective preference is not a one-byte 0 or 1.
    pub fn paragraph_typography(&self) -> Result<BinaryParagraphTypography, WpsError> {
        let read = |opcode| {
            match self.paragraph.iter().rev().find(|op| op.opcode == opcode) {
                None => Ok(None),
                Some(op) => match op.operand.as_slice() {
                    [0] => Ok(Some(false)),
                    [1] => Ok(Some(true)),
                    _ => Err(invalid(format!("invalid paragraph typography Bool8 0x{opcode:04x}"))),
                },
            }
        };
        Ok(BinaryParagraphTypography {
            kinsoku: read(0x2433)?,
            word_wrap: read(0x2434)?,
            overflow_punctuation: read(0x2435)?,
            compact_line_start_punctuation: read(0x2436)?,
            auto_space_latin: read(0x2437)?,
            auto_space_numbers: read(0x2438)?,
        })
    }

    /// Effective paragraph preference for East Asian line rules.
    #[must_use]
    pub fn kinsoku_enabled(&self) -> bool {
        self.paragraph
            .iter()
            .rev()
            .find(|op| op.opcode == 0x2433 && !op.operand.is_empty())
            .is_none_or(|op| op.operand[0] != 0)
    }

    /// Interpret the composed binary East Asian layout, bidi and font flags.
    #[must_use]
    pub fn complex_text(&self) -> ComplexTextProperties {
        let operand = |opcode| {
            self.character
                .iter()
                .rev()
                .find(|op| op.opcode == opcode && !op.operand.is_empty())
                .map(|op| op.operand.as_slice())
        };
        let asserted = |opcode| operand(opcode).and_then(|raw| raw.first()) == Some(&1);
        let mut out = ComplexTextProperties {
            right_to_left: asserted(0x085a),
            use_complex_script_font: asserted(0x0882) || asserted(0x085a),
            ..ComplexTextProperties::default()
        };
        if let Some([6, low, high, a, b, c, d]) = operand(0xca78) {
            let flags = u16::from_le_bytes([*low, *high]);
            out.vertical = flags & 1 != 0;
            out.combine = flags & 2 != 0;
            out.vertical_compressed = out.vertical && flags & 0x1000 != 0;
            out.combine_id = Some(u32::from_le_bytes([*a, *b, *c, *d]).to_string());
            if out.combine {
                out.combine_brackets = WarichuBrackets::from_binary((flags >> 8) & 7)
                    .map(|brackets| brackets.token().to_owned());
            }
        }
        out
    }
}
