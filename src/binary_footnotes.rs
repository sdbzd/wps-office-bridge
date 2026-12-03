//! Footnote references and stories in the shared binary UTF-16 piece table.

use std::ops::Range;

use crate::{BinaryWriter, WpsDocument, WpsError, WpsFormatError};
use crate::{container::STREAM_WORD_DOCUMENT, doc::resolve_units, subdoc::read_cps};

/// A binary footnote and its body range in the document piece table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryFootnote {
    /// UTF-16 position of the reference mark in the main story.
    pub reference_cp: u32,
    /// Whether the reference uses automatic numbering.
    pub automatic: bool,
    /// Global UTF-16 range including the footnote's final paragraph mark.
    pub body: Range<u32>,
}

/// Footnote separator and continuation stories in the binary piece table.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BinaryFootnoteStories {
    pub separator: Option<Range<u32>>,
    pub continuation_separator: Option<Range<u32>>,
    pub continuation_notice: Option<Range<u32>>,
}

impl WpsDocument {
    pub(crate) fn story_length(&self, index: usize, field: &str) -> Result<u32, WpsError> {
        let word = self.container.require(STREAM_WORD_DOCUMENT)?;
        let long_words = crate::fib::FIB_CSW_OFFSET + 4 + usize::from(self.fib.csw) * 2;
        word.get(long_words + index * 4..)
            .and_then(<[u8]>::first_chunk::<4>)
            .map(|bytes| u32::from_le_bytes(*bytes))
            .ok_or_else(|| WpsFormatError::Truncated(field.into()).into())
    }

    /// Read the stored footnote separator, continuation separator and notice.
    /// Ranges exclude the guard paragraph mark and use global UTF-16 CPs.
    /// # Errors
    /// Returns an error when the header story boundaries or guards are invalid.
    pub fn read_binary_footnote_stories(&self) -> Result<BinaryFootnoteStories, WpsError> {
        let count = self.layout_sections()?.len().max(1);
        let Some((offset, cps)) = self.header_story_boundaries(count)? else {
            return Ok(BinaryFootnoteStories::default());
        };
        let units = resolve_units(self.container.require(STREAM_WORD_DOCUMENT)?, &self.clx)?;
        let mut stories = [None, None, None];
        for (story, pair) in stories.iter_mut().zip(cps.windows(2)) {
            let start = offset + pair[0];
            let end = offset + pair[1];
            if start != end {
                if end - start < 2 || units.get((end - 1) as usize) != Some(&13) {
                    return Err(invalid("invalid footnote separator paragraph guard"));
                }
                *story = Some(start..end - 1);
            }
        }
        let [separator, continuation_separator, continuation_notice] = stories;
        Ok(BinaryFootnoteStories {
            separator,
            continuation_separator,
            continuation_notice,
        })
    }

    /// Read footnote references and body ranges in main-story order.
    /// # Errors
    /// Returns an error when the footnote tables or piece boundaries disagree.
    pub fn read_binary_footnotes(&self) -> Result<Vec<BinaryFootnote>, WpsError> {
        let refs = self.table_block(2)?;
        let texts = self.table_block(3)?;
        let length = self.story_length(4, "ccpFtn")?;
        let start = self.fib.ccp_text;
        let end = start
            .checked_add(length)
            .filter(|end| *end <= self.clx.total_chars())
            .ok_or_else(|| invalid("footnote story exceeds the piece table"))?;
        if length == 0 && refs.is_none() && texts.is_none() {
            return Ok(Vec::new());
        }
        let refs = refs.ok_or_else(|| invalid("missing PlcffndRef"))?;
        let texts = texts.ok_or_else(|| invalid("missing PlcffndTxt"))?;
        if refs.len() < 4 || !(refs.len() - 4).is_multiple_of(6) {
            return Err(invalid("invalid PlcffndRef size"));
        }
        let count = (refs.len() - 4) / 6;
        if texts.len() != (count + 2) * 4 {
            return Err(invalid("footnote table counts differ"));
        }
        if count == 0 && length == 0 {
            return Ok(Vec::new());
        }
        let (references, flags) = refs.split_at((count + 1) * 4);
        let references = read_cps(references)?;
        let boundaries = read_cps(&texts[..texts.len() - 4])?;
        if length == 0
            || boundaries.first() != Some(&0)
            || boundaries.last() != Some(&(length - 1))
            || boundaries.windows(2).any(|pair| pair[0] >= pair[1])
            || references[..count]
                .windows(2)
                .any(|pair| pair[0] >= pair[1])
        {
            return Err(invalid("invalid footnote boundaries"));
        }

        let units = resolve_units(self.container.require(STREAM_WORD_DOCUMENT)?, &self.clx)?;
        if units.get((end - 1) as usize) != Some(&13) {
            return Err(invalid("missing footnote story terminator"));
        }
        references[..count]
            .iter()
            .zip(flags.as_chunks::<2>().0)
            .zip(boundaries.windows(2))
            .map(|((&reference_cp, flag), cp)| {
                let automatic = u16::from_le_bytes(*flag) != 0;
                let body = start + cp[0]..start + cp[1];
                if reference_cp >= start
                    || automatic && units.get(reference_cp as usize) != Some(&2)
                    || units.get((body.end - 1) as usize) != Some(&13)
                {
                    return Err(invalid("invalid footnote reference or paragraph end"));
                }
                Ok(BinaryFootnote {
                    reference_cp,
                    automatic,
                    body,
                })
            })
            .collect()
    }
}

impl BinaryWriter<'_> {
    /// Replace equal-length footnote text at a UTF-16 range relative to its body.
    /// # Errors
    /// Returns an error for an unknown reference, an out-of-body range or an
    /// edit that would change the length or displace a document control mark.
    pub fn replace_footnote_text(
        &mut self,
        reference_cp: u32,
        relative: Range<u32>,
        text: &str,
    ) -> Result<(), WpsError> {
        let note = self
            .document()
            .read_binary_footnotes()?
            .into_iter()
            .find(|note| note.reference_cp == reference_cp)
            .ok_or_else(|| WpsError::Write("unknown footnote reference".into()))?;
        if relative.start > relative.end || relative.end > note.body.end - note.body.start {
            return Err(WpsError::Write(
                "text range is outside the footnote body".into(),
            ));
        }
        self.replace_text_range(
            note.body.start + relative.start..note.body.start + relative.end,
            text,
        )
    }
}

fn invalid(message: &str) -> WpsError {
    WpsFormatError::Inconsistent(message.into()).into()
}
