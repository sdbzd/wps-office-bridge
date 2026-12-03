//! Header and footer ranges in MS-DOC's shared UTF-16 piece table.

use std::ops::Range;

use crate::container::STREAM_WORD_DOCUMENT;
use crate::doc::resolve_units;
use crate::{
    BinaryWriter, HeaderFooterSlot, SectionHeaders, WpsDocument, WpsError, WpsFormatError,
};

impl WpsDocument {
    pub(crate) fn header_story_range(&self) -> Result<Range<u32>, WpsError> {
        let offset = self
            .fib
            .ccp_text
            .checked_add(self.story_length(4, "ccpFtn")?)
            .ok_or_else(|| malformed("header document CP overflow"))?;
        let end = offset
            .checked_add(self.story_length(5, "ccpHdd")?)
            .filter(|end| *end <= self.clx.total_chars())
            .ok_or_else(|| malformed("header document exceeds the piece table"))?;
        Ok(offset..end)
    }

    pub(crate) fn header_story_boundaries(
        &self,
        section_count: usize,
    ) -> Result<Option<(u32, Vec<u32>)>, WpsError> {
        let header = self.header_story_range()?;
        let length = header.end - header.start;
        let plc = self.table_block(11)?;
        if length == 0 {
            // Some writers store a blank table even without a header story.
            if plc.is_some_and(|plc| {
                plc.len() < 4
                    || !plc.len().is_multiple_of(4)
                    || plc[..plc.len() - 4].iter().any(|byte| *byte != 0)
            }) {
                return Err(malformed("PlcfHdd has no header subdocument"));
            }
            return Ok(None);
        }
        let plc = plc.ok_or_else(|| truncated("PlcfHdd"))?;
        // Six note stories, six slots per section, then the last boundary and sentinel.
        let expected = 6 + section_count * 6 + 2;
        if plc.len() != expected * 4 {
            return Err(malformed("PlcfHdd does not match the section count"));
        }
        let cps = crate::subdoc::read_cps(&plc[..plc.len() - 4])?;
        if cps.first() != Some(&0)
            || cps.last() != Some(&(length - 1))
            || cps.windows(2).any(|pair| pair[0] > pair[1])
        {
            return Err(malformed("invalid PlcfHdd boundaries"));
        }
        Ok(Some((header.start, cps)))
    }

    /// Read the six header/footer slots of each section. Ranges are global
    /// UTF-16 CPs and exclude the guard paragraph between stories.
    ///
    /// # Errors
    /// Returns an error for inconsistent subdocument bounds, a malformed
    /// PlcfHdd, or unreadable section properties.
    pub fn section_headers(&self) -> Result<Vec<SectionHeaders<Range<u32>>>, WpsError> {
        let sections = self.layout_sections()?;
        let section_count = sections.len().max(1);
        let even = self
            .table_block(31)?
            .and_then(|dop| dop.first())
            .is_some_and(|flags| flags & 1 != 0);
        let mut ranges = Vec::new();
        if let Some((offset, cps)) = self.header_story_boundaries(section_count)? {
            let units = resolve_units(self.container.require(STREAM_WORD_DOCUMENT)?, &self.clx)?;
            for pair in cps[6..].windows(2) {
                let start = offset + pair[0];
                let end = offset + pair[1];
                if start == end {
                    ranges.push(None);
                    continue;
                }
                if end - start < 2 || units[(end - 2) as usize..end as usize] != [13, 13] {
                    return Err(malformed("invalid header/footer paragraph guard"));
                }
                ranges.push(Some(start..end - 1));
            }
        }
        let mut result = Vec::with_capacity(section_count);
        for index in 0..section_count {
            let first = sections
                .get(index)
                .and_then(|section| {
                    section
                        .modifiers
                        .iter()
                        .rev()
                        .find(|modifier| modifier.opcode == 0x300a)
                })
                .is_some_and(|modifier| modifier.operand == [1]);
            let declared =
                std::array::from_fn(|slot| ranges.get(index * 6 + slot).cloned().flatten());
            result.push(SectionHeaders::new(first, even, declared, result.last()));
        }
        Ok(result)
    }
}

impl BinaryWriter<'_> {
    /// Replace a range within a section's own header or footer. The range is
    /// relative to that story in UTF-16 units and the replacement must have
    /// the same length. Following sections that inherit this slot see the edit.
    ///
    /// # Errors
    /// Returns an error for missing or inherited slots, out-of-story ranges,
    /// and edits that fail the regular preserving text checks.
    pub fn replace_section_header_text(
        &mut self,
        section: usize,
        slot: HeaderFooterSlot,
        relative: Range<u32>,
        text: &str,
    ) -> Result<(), WpsError> {
        let sections = self.document().section_headers()?;
        let story = sections
            .get(section)
            .and_then(|section| section.declared(slot))
            .ok_or_else(|| {
                WpsError::Write("section has no explicit header/footer for this slot".into())
            })?;
        if relative.start > relative.end || relative.end > story.end - story.start {
            return Err(WpsError::Write(
                "text range is outside the header/footer story".into(),
            ));
        }
        self.replace_text_range(
            story.start + relative.start..story.start + relative.end,
            text,
        )
    }
}

fn malformed(message: &str) -> WpsError {
    WpsFormatError::Inconsistent(message.into()).into()
}

fn truncated(message: &str) -> WpsError {
    WpsFormatError::Truncated(message.into()).into()
}
