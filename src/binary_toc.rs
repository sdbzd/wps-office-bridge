//! Stored, inert main-story TOC results in a binary Writer piece table.

use std::ops::Range;

use crate::{WpsDocument, WpsError, WpsFormatError};
use crate::{container::STREAM_WORD_DOCUMENT, doc::resolve_units};

/// One complete top-level TOC field with a stored result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryCachedToc {
    /// UTF-16 field extent, including the begin and end marker.
    pub field: Range<u32>,
    /// Result paragraphs in the stored order, including real blank lines.
    pub paragraphs: Vec<BinaryCachedTocParagraph>,
}

/// A visible paragraph in a stored TOC result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryCachedTocParagraph {
    /// Visible UTF-16 fragments, without field codes or paragraph marks.
    /// Use these positions to recover source run formatting.
    pub spans: Vec<Range<u32>>,
    /// Original UTF-16 CP of the visible paragraph mark, if present.
    pub mark_cp: Option<u32>,
    /// Cached text, including stored tab characters, with no field evaluation.
    pub text: String,
}

impl WpsDocument {
    /// Read well-formed top-level main-story TOC fields with cached results.
    ///
    /// This records saved display text and positions, not computed page
    /// numbers, hyperlinks, formatting, or a regenerated table of contents.
    /// Hidden code in nested fields is never included. A TOC with unmatched
    /// or repeated controls is not reported as a partial result.
    ///
    /// # Errors
    /// Returns an error if the piece table cannot be read or the main story
    /// exceeds the resolved UTF-16 data.
    pub fn read_binary_cached_tocs(&self) -> Result<Vec<BinaryCachedToc>, WpsError> {
        let word = self.container.require(STREAM_WORD_DOCUMENT)?;
        let units = resolve_units(word, &self.clx)?;
        let main = units
            .get(..self.fib.ccp_text as usize)
            .ok_or_else(|| WpsFormatError::Truncated("TOC main story".into()))?;
        Ok(read(main))
    }
}

const BEGIN: u16 = 0x13;
const SEPARATE: u16 = 0x14;
const END: u16 = 0x15;
const PARAGRAPH: u16 = 0x0d;

#[derive(Default)]
struct Candidate {
    paragraphs: Vec<BinaryCachedTocParagraph>,
    spans: Vec<Range<u32>>,
}

impl Candidate {
    fn add(&mut self, cp: u32) {
        if let Some(last) = self.spans.last_mut()
            && last.end == cp
        {
            last.end = cp + 1;
            return;
        }
        self.spans.push(cp..cp + 1);
    }

    fn finish_paragraph(&mut self, mark_cp: Option<u32>, units: &[u16]) {
        let spans = std::mem::take(&mut self.spans);
        let visible: Vec<u16> = spans
            .iter()
            .flat_map(|r| units[r.start as usize..r.end as usize].iter().copied())
            .collect();
        self.paragraphs.push(BinaryCachedTocParagraph {
            spans,
            mark_cp,
            text: String::from_utf16_lossy(&visible),
        });
    }
}

fn is_toc(instr: &[u16]) -> bool {
    let mut word = instr
        .iter()
        .copied()
        .skip_while(|&ch| ch == u16::from(b' ') || ch == u16::from(b'\t'));
    b"TOC".iter().all(|upper| {
        word.next()
            .and_then(|ch| u8::try_from(ch).ok())
            .is_some_and(|ch| ch.eq_ignore_ascii_case(upper))
    }) && word.next().is_none_or(|ch| matches!(ch, 9 | 32))
}

fn read(units: &[u16]) -> Vec<BinaryCachedToc> {
    let mut found = Vec::new();
    let mut frames = Vec::new(); // true after the frame's unique separator
    let mut hidden = 0_usize;
    let mut root = 0_u32;
    let mut invalid_root = false;
    let mut candidate = None::<Candidate>;
    for (i, &unit) in units.iter().enumerate() {
        // The caller bounds this slice by the u32 main-story length.
        let cp = i as u32;
        match unit {
            BEGIN => {
                if frames.is_empty() {
                    root = cp;
                    invalid_root = false;
                }
                frames.push(false);
                hidden += 1;
            }
            SEPARATE => {
                let top_level = frames.len() == 1;
                if let Some(separated) = frames.last_mut() {
                    if *separated {
                        candidate = None;
                        invalid_root = true;
                    } else {
                        *separated = true;
                        hidden -= 1;
                        if top_level && !invalid_root && is_toc(&units[root as usize + 1..i]) {
                            candidate = Some(Candidate::default());
                        }
                    }
                }
            }
            END => {
                if let Some(separated) = frames.pop() {
                    hidden -= usize::from(!separated);
                    if frames.is_empty()
                        && let Some(mut toc) = candidate.take()
                    {
                        if !toc.spans.is_empty() {
                            toc.finish_paragraph(None, units);
                        }
                        found.push(BinaryCachedToc {
                            field: root..cp + 1,
                            paragraphs: toc.paragraphs,
                        });
                    }
                }
            }
            _ if hidden == 0 => {
                if let Some(toc) = &mut candidate {
                    if unit == PARAGRAPH {
                        toc.finish_paragraph(Some(cp), units);
                    } else {
                        toc.add(cp);
                    }
                }
            }
            _ => {}
        }
    }
    found
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::read;

    #[test]
    fn nested_toc_codes_are_hidden_but_paragraphs_tabs_and_true_utf16_ranges_survive() {
        let input: Vec<u16> = concat!(
            "😀before\u{13} toc \\o \u{14}",
            "\u{13}HYPERLINK \\l x\u{14}第一章😀\t",
            "\u{13}PAGEREF x\u{14}42\u{15}\u{15}\r\r",
            "\u{13}NO_RESULT\u{13}DATE\u{14}hidden\u{15}\u{15}",
            "第二章\t43\u{15}after"
        ).encode_utf16().collect();
        let items = read(&input);
        assert_eq!(items.len(), 1);
        let toc = &items[0];
        assert_eq!(toc.field.start, 8);
        assert_eq!(toc.paragraphs.iter().map(|p| p.text.as_str()).collect::<Vec<_>>(),
                   ["第一章😀\t42", "", "第二章\t43"]);
        assert!(toc.paragraphs[2].mark_cp.is_none());
        assert_eq!(toc.paragraphs[0].spans.len(), 2);
        for p in &toc.paragraphs {
            let raw: Vec<_> = p.spans.iter().flat_map(|r| input[r.start as usize..r.end as usize].iter().copied()).collect();
            assert_eq!(String::from_utf16(&raw).unwrap(), p.text);
            if let Some(mark) = p.mark_cp {
                assert_eq!(input[mark as usize], 13);
            }
        }
    }

    #[test]
    fn other_unclosed_nested_and_duplicate_separator_fields_are_not_tocs() {
        for case in [
            "\u{13}TOCBOOKMARK\u{14}x\u{15}",
            "\u{13}TOC\u{14}unclosed",
            "\u{13}OTHER\u{14}\u{13}TOC\u{14}x\u{15}\u{15}",
            "\u{13}TOC\u{14}a\u{13}PAGEREF\u{14}x\u{14}y\u{15}\u{15}",
            "\u{13}TOC\u{15}",
            "\u{13}TOC \u{13}DATE\u{14}x\u{14}y\u{15}\u{14}z\u{15}",
        ] {
            assert!(read(&case.encode_utf16().collect::<Vec<_>>()).is_empty(), "{case:?}");
        }
    }
}
