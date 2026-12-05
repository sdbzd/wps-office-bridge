//! Binary main and header textbox stories and stored shape associations.

use std::ops::Range;

use crate::{WpsDocument, WpsError, WpsFormatError};
use crate::{container::STREAM_WORD_DOCUMENT, doc::resolve_units, subdoc::read_cps};

const FTXBXS_SIZE: usize = 22;

/// Story containing a binary textbox's anchor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryTextboxStory {
    Main,
    Header,
}

/// A stored textbox body associated with an OfficeArt shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryTextbox {
    pub story: BinaryTextboxStory,
    /// Shape where the stored text begins, not a resolved linked-shape chain.
    pub shape_id: u32,
    /// Global UTF-16 body range including the terminal paragraph mark.
    pub body: Range<u32>,
}

impl WpsDocument {
    /// Read stored main and header textbox bodies in story/PLC order.
    ///
    /// Reusable entries do not represent visible textboxes. The stored shape
    /// IDs do not resolve linked boxes, anchor placement, groups or watermarks.
    ///
    /// # Errors
    /// Returns an error if a stored table, shape association, story range or
    /// terminating paragraph mark is malformed.
    pub fn read_binary_textboxes(&self) -> Result<Vec<BinaryTextbox>, WpsError> {
        let main = self.table_block(56)?;
        let header = self.table_block(58)?;
        let main_len = self.textbox_story_length(9, "ccpTxbx")?;
        let header_len = self.textbox_story_length(10, "ccpHdrTxbx")?;
        if main.is_none() && header.is_none() && main_len == 0 && header_len == 0 {
            return Ok(Vec::new());
        }
        let start = [(4, "ccpFtn"), (5, "ccpHdd"), (7, "ccpAtn"), (8, "ccpEdn")]
            .into_iter()
            .try_fold(self.fib.ccp_text, |base, (field, name)| {
                base.checked_add(self.textbox_story_length(field, name)?)
                    .ok_or_else(|| invalid("textbox story offset overflow"))
            })?;
        let header_start = start.checked_add(main_len)
            .ok_or_else(|| invalid("textbox story offset overflow"))?;
        header_start.checked_add(header_len)
            .filter(|end| *end <= self.clx.total_chars())
            .ok_or_else(|| invalid("textbox story exceeds the piece table"))?;

        let mut boxes = Vec::new();
        for (table, base, len, story) in [
            (main, start, main_len, BinaryTextboxStory::Main),
            (header, header_start, header_len, BinaryTextboxStory::Header),
        ] {
            match (table, len) {
                (None, 0) => {}
                (Some(plc), len) if len != 0 => boxes.extend(read_plc(plc, base, len, story)?),
                _ => return Err(invalid("textbox story and table presence differ")),
            }
        }
        let units = resolve_units(self.container.require(STREAM_WORD_DOCUMENT)?, &self.clx)?;
        if boxes.iter().any(|item| units.get((item.body.end - 1) as usize) != Some(&13)) {
            return Err(invalid("missing textbox paragraph end"));
        }
        Ok(boxes)
    }

    fn textbox_story_length(&self, index: usize, name: &str) -> Result<u32, WpsError> {
        if usize::from(self.fib.cslw) > index {
            self.story_length(index, name)
        } else {
            Ok(0)
        }
    }
}

fn read_plc(
    plc: &[u8], base: u32, len: u32, story: BinaryTextboxStory,
) -> Result<Vec<BinaryTextbox>, WpsError> {
    let count = plc.len().checked_sub(4)
        .filter(|size| *size != 0 && size.is_multiple_of(FTXBXS_SIZE + 4))
        .ok_or_else(|| invalid("invalid textbox PLC size"))? / (FTXBXS_SIZE + 4);
    base.checked_add(len).ok_or_else(|| invalid("textbox story end overflow"))?;
    let (cps, records) = plc.split_at((count + 1) * 4);
    let cps = read_cps(cps)?;
    let mut boxes = Vec::new();
    // The last FTXBXS is reusable regardless of fReusable. Neither its
    // (often out-of-story) ending CP nor its shape field describes an object.
    for (record, pair) in records.as_chunks::<FTXBXS_SIZE>().0.iter().take(count - 1).zip(cps.windows(2)) {
        let [a, b] = [pair[0], pair[1]];
        let span = b.checked_sub(a).filter(|span| *span > 0 && b <= len)
            .ok_or_else(|| invalid("invalid textbox boundaries"))?;
        let reusable = u16::from_le_bytes([record[8], record[9]]);
        if reusable & 1 != 0 {
            if span != 1 {
                return Err(invalid("invalid spare textbox span"));
            }
            continue;
        }
        let id = u32::from_le_bytes([record[14], record[15], record[16], record[17]]);
        if reusable != 0 || span < 2 || id == 0 {
            return Err(invalid("invalid active textbox record"));
        }
        boxes.push(BinaryTextbox { story, shape_id: id, body: base + a..base + b });
    }
    Ok(boxes)
}

fn invalid(message: &str) -> WpsError {
    WpsFormatError::Inconsistent(message.into()).into()
}

#[cfg(test)]
mod tests {
    use super::{BinaryTextbox, BinaryTextboxStory, FTXBXS_SIZE, read_plc};

    #[test]
    fn textbox_plc_ignores_the_last_placeholder_but_checks_actual_bounds() {
        let mut plc = [0_u32, 4, 5, 10, 100].iter().flat_map(|cp| cp.to_le_bytes()).collect::<Vec<_>>();
        for (flags, id) in [(0_u16, 1025_u32), (3, 0), (0, 1027), (0, 0)] {
            let mut record = [0; FTXBXS_SIZE];
            record[8..10].copy_from_slice(&flags.to_le_bytes());
            record[14..18].copy_from_slice(&id.to_le_bytes());
            plc.extend(record);
        }
        let story = BinaryTextboxStory::Main;
        assert_eq!(
            read_plc(&plc, 50, 11, story).ok(),
            Some(vec![
                BinaryTextbox { story, shape_id: 1025, body: 50..54 },
                BinaryTextbox { story, shape_id: 1027, body: 55..60 },
            ]),
        );
        assert!(read_plc(&plc, 50, 9, story).is_err());
        assert!(read_plc(&plc, u32::MAX - 5, 11, story).is_err());
        assert!(read_plc(&plc[..plc.len() - 1], 50, 11, story).is_err());
        plc[8..12].copy_from_slice(&6_u32.to_le_bytes());
        assert!(read_plc(&plc, 50, 11, story).is_err());
    }
}
