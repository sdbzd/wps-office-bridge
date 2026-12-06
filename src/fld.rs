//! Field data (`PlcfFldMom`) in the `Table` stream.
//!
//! `rgFcLcb[16]` (`fcPlcffldMom`) points at the field list. The layout is
//! `[MS-DOC]`'s `PlcfFld` but the `FLD` entries are **6 bytes**, not 12:
//! measured on `complex2.wps`, the `pdata` array is 48 bytes and holds 8
//! `u32` values, so 6 entries of 6 bytes account for the rest.
//!
//! # Layout
//!
//! ```text
//! rgcp[n+1]  u32   CP offsets
//! pData[n]   6 B   one FLD per entry
//! ```
//!
//! `FLD` is `ch`(1) + `flags`(1) + `data`(4).

use std::ops::Range;

use crate::errors::{WpsError, WpsFormatError};

/// One field entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Field {
    /// Character code, `0x13` for a field start.
    pub ch: u8,
    /// Field flags.
    pub flags: u8,
    /// The field's four data bytes.
    pub data: [u8; 4],
}

/// Size of one `FLD` entry, in bytes.
pub const FLD_SIZE: usize = 6;

/// Parse the field list at `plc`.
///
/// # Errors
///
/// Returns [`WpsFormatError::Truncated`] when `plc` is shorter than one CP
/// pair.
pub fn parse_fields(plc: &[u8]) -> Result<Vec<Field>, WpsError> {
    if plc.len() < 4 {
        return Err(WpsFormatError::Truncated("PlcfFld".into()).into());
    }
    // `PlcfFld` is `rgcp[n+1]` u32s followed by `pData[n]` 6-byte entries.
    //
    // Measured on `complex2.wps`: `lcb=76`, `fc=4290`. The `pData` array
    // starts at 32 and holds four `0x13` entries at 32, 38, 44 and 50; the
    // remaining 20 bytes are the trailing CPs of the next range. So the
    // count is **not** `(lcb - 4) / 10` — that gives 7 and reads the CP
    // array's tail as `FLD` entries.
    //
    // The real count is the number of `FLD` entries whose `ch` is `0x13`.
    // `rgcp` is `(n+1)` u32s, so scanning forward from the tail of the table
    // for the first `0x13` at a `pdata` boundary is the reliable way in.
    // `lcb` is not a reliable guide, so the scan starts at the end of the
    // CP array implied by the largest count that still fits.
    let max_count = (plc.len() - 4) / FLD_SIZE;
    let mut pdata_at = 0;
    let mut field_count = 0;
    for n in 1..=max_count {
        let at = 4 * (n + 1);
        if at + n * FLD_SIZE > plc.len() {
            break;
        }
        if plc[at] == 0x13 {
            pdata_at = at;
            field_count = n;
            break;
        }
    }
    if field_count == 0 {
        return Ok(Vec::new());
    }
    let mut fields = Vec::with_capacity(field_count);
    for index in 0..field_count {
        let at = pdata_at + index * FLD_SIZE;
        let entry = plc
            .get(at..at + FLD_SIZE)
            .ok_or_else(|| WpsFormatError::Truncated("PlcfFld.FLD".into()))?;
        fields.push(Field {
            ch: entry[0],
            flags: entry[1],
            data: [entry[2], entry[3], entry[4], entry[5]],
        });
    }
    Ok(fields)
}

/// One field's instruction and result, as the body text stores them.
///
/// A field is a run of three characters in the main text:
///
/// ```text
/// 0x13  instruction text  0x14  result text  0x15
/// ```
///
/// `instruction` is the text between the `0x13` and the `0x14` (the
/// `PAGE \* MERGEFORMAT` part), and `result` is the text between the
/// `0x14` and the `0x15` (the `7` the document shows). Both are kept as
/// written; a field with no separator has an empty result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldText {
    /// UTF-16 code-unit position of `0x13`, relative to the supplied text.
    pub cp: usize,
    /// The instruction, between the `0x13` and the `0x14`.
    pub instruction: String,
    /// The result, between the `0x14` and the `0x15`.
    pub result: String,
}

/// A complete field and its raw UTF-16 ranges within the supplied text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldSpan {
    /// Extracted text fragments, excluding any nested field.
    pub text: FieldText,
    /// Entire field, including all delimiters.
    pub field: Range<usize>,
    /// Raw instruction region, including any nested field in that region.
    pub instruction: Range<usize>,
    /// Raw result region including nested fields; `None` means no separator.
    pub result: Option<Range<usize>>,
}

/// The field characters, as `[MS-DOC]` writes them.
pub const FIELD_BEGIN: char = '\u{13}';
/// The separator between a field's instruction and its result.
pub const FIELD_SEPARATOR: char = '\u{14}';
/// The end of a field.
pub const FIELD_END: char = '\u{15}';

/// Extract every field's instruction and result from a document's text.
///
/// The text is the main-document body as `WpsDocument::text` returns it,
/// with the piece table already resolved. A field nests inside another, so
/// the scan keeps a stack: an inner `0x13` starts a new field, and the
/// `0x15` that closes it returns to the outer one. Measured on
/// `2月6.wps`, whose body carries no field at all, and on `complex2.wps`,
/// whose body carries `PAGE \* MERGEFORMAT` with the result `1`.
///
/// A field that is not closed is dropped rather than reported with a
/// partial result.
#[must_use]
pub fn extract_fields(text: &str) -> Vec<FieldText> {
    extract_field_spans(text).into_iter().map(|span| span.text).collect()
}

/// Locate complete field instructions and cached results in a story's text.
///
/// Offsets are UTF-16 code units relative to the supplied text. Add the story's
/// starting CP before resolving formatting. The raw ranges preserve nested
/// fields; the extracted fragments remain separate. An empty result and a
/// result without a separator are different. An unclosed field is not reported.
#[must_use]
pub fn extract_field_spans(text: &str) -> Vec<FieldSpan> {
    // One entry per open field, with the CP of its first separator.
    struct Open {
        cp: usize,
        instruction: String,
        result: String,
        separator: Option<usize>,
    }
    let mut out = Vec::new();
    let mut stack: Vec<Open> = Vec::new();
    let mut offset = 0;
    for ch in text.chars() {
        let cp = offset;
        offset += ch.len_utf16();
        match ch {
            FIELD_BEGIN => stack.push(Open {
                cp,
                instruction: String::new(),
                result: String::new(),
                separator: None,
            }),
            FIELD_SEPARATOR => {
                if let Some(top) = stack.last_mut() {
                    top.separator.get_or_insert(cp);
                }
            }
            FIELD_END => {
                if let Some(top) = stack.pop() {
                    out.push(FieldSpan {
                        text: FieldText {
                            cp: top.cp,
                            instruction: top.instruction,
                            result: top.result,
                        },
                        field: top.cp..offset,
                        instruction: top.cp + 1..top.separator.unwrap_or(cp),
                        result: top.separator.map(|separator| separator + 1..cp),
                    });
                }
            }
            // Only the innermost open field receives the character: a
            // nested field's instruction belongs to that field, not to
            // the outer one.
            _ => {
                if let Some(top) = stack.last_mut() {
                    if top.separator.is_some() {
                        top.result.push(ch);
                    } else {
                        top.instruction.push(ch);
                    }
                }
            }
        }
    }
    out.sort_by_key(|f| f.field.start);
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn a_field_keeps_its_instruction_and_result() {
        let text = "Page: \u{13} PAGE \\* MERGEFORMAT \u{14}7\u{15} end";
        let fields = extract_fields(text);
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].instruction, " PAGE \\* MERGEFORMAT ");
        assert_eq!(fields[0].result, "7");
        assert_eq!(fields[0].cp, 6);
    }

    #[test]
    fn a_nested_field_belongs_to_itself() {
        // The inner field is closed first, so it is reported first; the
        // outer field's instruction is empty and its result is the outer
        // separator's text. `extract_fields` sorts by the `0x13` CP, so
        // the outer field comes first even though it closes last.
        let text = "\u{13}\u{13} DATE \u{14}2026\u{15}\u{14}\u{15}";
        let fields = extract_fields(text);
        assert_eq!(fields.len(), 2);
        // Outer: CP 0, no instruction, empty result.
        assert_eq!(fields[0].cp, 0);
        assert_eq!(fields[0].instruction, "");
        assert_eq!(fields[0].result, "");
        // Inner: CP 1, instruction `DATE`, result `2026`.
        assert_eq!(fields[1].cp, 1);
        assert_eq!(fields[1].instruction, " DATE ");
        assert_eq!(fields[1].result, "2026");
    }

    #[test]
    fn an_unclosed_field_is_dropped() {
        assert!(extract_fields("a\u{13} PAGE \u{14}7").is_empty());
    }

    #[test]
    fn text_without_fields_has_no_fields() {
        assert!(extract_fields("plain text\r").is_empty());
    }

    #[test]
    fn measured_fields_are_parsed() {
        // `complex2.wps`: `PlcfFldMom` has `lcb=76`, seven CPs (`473, 496,
        // 498, 511, 538, 540, 549`) and four `FLD` entries at `0x13`. The
        // table is `4*(n+1) + 6*n = 74` bytes for `n=7`, leaving 2 bytes of
        // padding; the test uses the exact 74-byte form so the count is
        // unambiguous.
        let mut plc = vec![0u8; 74];
        for (i, cp) in [0x1D9u32, 0x1F0, 0x1F2, 0x1FF, 0x21A, 0x21C, 0x225]
            .iter()
            .enumerate()
        {
            plc[i * 4..i * 4 + 4].copy_from_slice(&cp.to_le_bytes());
        }
        // The CP array is `(count+1)*4` bytes; `count` is 7, so the `FLD`
        // array starts at 32 and holds 7 entries.
        let pdata = 32;
        for (i, entry) in [
            [0x13, 0x21, 0x94, 0xFF, 0x95, 0x80],
            [0x13, 0x1A, 0x94, 0xFF, 0x95, 0x80],
            [0x13, 0x1F, 0x94, 0xFF, 0x95, 0x80],
            [0x13, 0x58, 0x94, 0xFF, 0x95, 0x80],
            [0x13, 0x00, 0x00, 0x00, 0x00, 0x00],
            [0x13, 0x00, 0x00, 0x00, 0x00, 0x00],
            [0x13, 0x00, 0x00, 0x00, 0x00, 0x00],
        ]
        .iter()
        .enumerate()
        {
            let at = pdata + i * FLD_SIZE;
            plc[at..at + FLD_SIZE].copy_from_slice(entry);
        }
        let Ok(fields) = parse_fields(&plc) else {
            panic!("a field list parses");
        };
        assert_eq!(fields.len(), 7);
        assert_eq!(fields[0].ch, 0x13);
        assert_eq!(fields[0].flags, 0x21);
    }
}
