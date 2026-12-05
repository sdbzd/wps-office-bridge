//! Footnote and endnote references and stories in the binary UTF-16 piece table.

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

/// The owner of a table in a footnote body, in the input table order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BinaryFootnoteTableBinding {
    /// Main-story footnote reference position, not the start of the table.
    pub reference_cp: u32,
    /// Index into the unfiltered table slice supplied by the caller.
    pub table_index: usize,
}

/// A binary endnote and its body range in the document piece table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryEndnote {
    /// UTF-16 position of the reference mark in the main story.
    pub reference_cp: u32,
    /// Whether the reference uses automatic numbering.
    pub automatic: bool,
    /// Global UTF-16 range including the endnote's final paragraph mark.
    pub body: Range<u32>,
}

/// Footnote separator and continuation stories in the binary piece table.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BinaryFootnoteStories {
    pub separator: Option<Range<u32>>,
    pub continuation_separator: Option<Range<u32>>,
    pub continuation_notice: Option<Range<u32>>,
}

/// Endnote separator and continuation stories in the binary piece table.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BinaryEndnoteStories {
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
        let [separator, continuation_separator, continuation_notice] =
            self.note_separator_stories(0)?;
        Ok(BinaryFootnoteStories {
            separator,
            continuation_separator,
            continuation_notice,
        })
    }

    /// Read endnote separator, continuation separator and notice ranges.
    /// Ranges exclude the guard paragraph mark and use global UTF-16 CPs.
    /// # Errors
    /// Returns an error when the header story boundaries or guards are invalid.
    pub fn read_binary_endnote_stories(&self) -> Result<BinaryEndnoteStories, WpsError> {
        let [separator, continuation_separator, continuation_notice] =
            self.note_separator_stories(3)?;
        Ok(BinaryEndnoteStories {
            separator,
            continuation_separator,
            continuation_notice,
        })
    }

    fn note_separator_stories(&self, first: usize) -> Result<[Option<Range<u32>>; 3], WpsError> {
        let count = self.layout_sections()?.len().max(1);
        let Some((offset, cps)) = self.header_story_boundaries(count)? else {
            return Ok([None, None, None]);
        };
        let units = resolve_units(self.container.require(STREAM_WORD_DOCUMENT)?, &self.clx)?;
        let mut stories = [None, None, None];
        for (story, pair) in stories.iter_mut().zip(cps.windows(2).skip(first)) {
            let start = offset + pair[0];
            let end = offset + pair[1];
            if start != end {
                if end - start < 2 || units.get((end - 1) as usize) != Some(&13) {
                    return Err(invalid("invalid note separator paragraph guard"));
                }
                *story = Some(start..end - 1);
            }
        }
        Ok(stories)
    }

    /// Map stored tables to the footnote bodies that contain them.
    ///
    /// Pass the unfiltered tables from `self.table_structure()` so the returned
    /// indices and nested-table parent references use the same numbering.
    /// A main-story table that contains a footnote reference is not itself
    /// attached to that note. This does not change any document data or paginate
    /// content.
    ///
    /// # Errors
    /// Returns an error for invalid footnote metadata or a table crossing a
    /// footnote-body boundary.
    pub fn bind_binary_footnote_tables(
        &self,
        tables: &[crate::BinaryTable],
    ) -> Result<Vec<BinaryFootnoteTableBinding>, WpsError> {
        let notes = self.read_binary_footnotes()?;
        let mut bindings = Vec::new();
        for (table_index, table) in tables.iter().enumerate() {
            let index = notes.partition_point(|note| note.body.end <= table.cp.start);
            let Some(note) = notes.get(index).filter(|note| note.body.start < table.cp.end)
            else {
                continue;
            };
            if table.cp.start < note.body.start || table.cp.end > note.body.end {
                return Err(invalid("table crosses a footnote body boundary"));
            }
            bindings.push(BinaryFootnoteTableBinding {
                reference_cp: note.reference_cp,
                table_index,
            });
        }
        Ok(bindings)
    }

    /// Read footnote references and body ranges in main-story order.
    /// # Errors
    /// Returns an error when the footnote tables or piece boundaries disagree.
    pub fn read_binary_footnotes(&self) -> Result<Vec<BinaryFootnote>, WpsError> {
        let length = self.story_length(4, "ccpFtn")?;
        self.read_binary_notes(
            self.fib.ccp_text,
            length,
            [2, 3],
            |reference_cp, automatic, body| BinaryFootnote {
                reference_cp,
                automatic,
                body,
            },
        )
    }

    /// Read endnote references and body ranges in main-story order.
    /// # Errors
    /// Returns an error when endnote tables or piece boundaries disagree.
    pub fn read_binary_endnotes(&self) -> Result<Vec<BinaryEndnote>, WpsError> {
        let length = self.story_length(8, "ccpEdn")?;
        let start = [(4, "ccpFtn"), (5, "ccpHdd"), (7, "ccpAtn")]
            .into_iter()
            .try_fold(self.fib.ccp_text, |offset, (field, name)| {
                offset
                    .checked_add(self.story_length(field, name)?)
                    .ok_or_else(|| invalid("endnote story offset overflow"))
            })?;
        self.read_binary_notes(start, length, [46, 47], |reference_cp, automatic, body| {
            BinaryEndnote {
                reference_cp,
                automatic,
                body,
            }
        })
    }

    fn read_binary_notes<T>(
        &self,
        start: u32,
        length: u32,
        [reference_index, text_index]: [usize; 2],
        from_parts: impl Fn(u32, bool, Range<u32>) -> T,
    ) -> Result<Vec<T>, WpsError> {
        let refs = self.table_block(reference_index)?;
        let texts = self.table_block(text_index)?;
        let end = start
            .checked_add(length)
            .filter(|end| *end <= self.clx.total_chars())
            .ok_or_else(|| invalid("note story exceeds the piece table"))?;
        if length == 0 && refs.is_none() && texts.is_none() {
            return Ok(Vec::new());
        }
        let refs = refs.ok_or_else(|| invalid("missing note reference table"))?;
        let texts = texts.ok_or_else(|| invalid("missing note text table"))?;
        if refs.len() < 4 || !(refs.len() - 4).is_multiple_of(6) {
            return Err(invalid("invalid note reference table size"));
        }
        let count = (refs.len() - 4) / 6;
        if texts.len() != (count + 2) * 4 {
            return Err(invalid("note table counts differ"));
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
            return Err(invalid("invalid note boundaries"));
        }

        let units = resolve_units(self.container.require(STREAM_WORD_DOCUMENT)?, &self.clx)?;
        if units.get((end - 1) as usize) != Some(&13) {
            return Err(invalid("missing note story terminator"));
        }
        references[..count]
            .iter()
            .zip(flags.as_chunks::<2>().0)
            .zip(boundaries.windows(2))
            .map(|((&reference_cp, flag), cp)| {
                let automatic = u16::from_le_bytes(*flag) != 0;
                let body = start + cp[0]..start + cp[1];
                if reference_cp >= self.fib.ccp_text
                    || automatic && units.get(reference_cp as usize) != Some(&2)
                    || units.get((body.end - 1) as usize) != Some(&13)
                {
                    return Err(invalid("invalid note reference or paragraph end"));
                }
                Ok(from_parts(reference_cp, automatic, body))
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
        self.replace_note_range(note.body, relative, text)
    }

    /// Replace equal-length endnote text at a UTF-16 range relative to its body.
    /// # Errors
    /// Returns an error for an unknown reference, an out-of-body range or an
    /// edit that would change the length or displace a document control mark.
    pub fn replace_endnote_text(
        &mut self,
        reference_cp: u32,
        relative: Range<u32>,
        text: &str,
    ) -> Result<(), WpsError> {
        let note = self
            .document()
            .read_binary_endnotes()?
            .into_iter()
            .find(|note| note.reference_cp == reference_cp)
            .ok_or_else(|| WpsError::Write("unknown endnote reference".into()))?;
        self.replace_note_range(note.body, relative, text)
    }

    fn replace_note_range(
        &mut self,
        body: Range<u32>,
        relative: Range<u32>,
        text: &str,
    ) -> Result<(), WpsError> {
        if relative.start > relative.end || relative.end > body.end - body.start {
            return Err(WpsError::Write(
                "text range is outside the note body".into(),
            ));
        }
        self.replace_text_range(body.start + relative.start..body.start + relative.end, text)
    }
}

fn invalid(message: &str) -> WpsError {
    WpsFormatError::Inconsistent(message.into()).into()
}
