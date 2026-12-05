//! Reference points and body boundaries in binary Writer comment stories.

use std::ops::Range;

use crate::{WpsDocument, WpsError, WpsFormatError};
use crate::{container::STREAM_WORD_DOCUMENT, doc::resolve_units, subdoc::read_cps};

const ATRD_PRE10_SIZE: usize = 30;

/// Stored locations for a binary comment, without interpreting its author,
/// annotation bookmark, or reply tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryComment {
    /// UTF-16 position of the reference mark in the main document.
    /// This is a point, not the full annotated text selection.
    pub reference_cp: u32,
    /// Global UTF-16 range of the comment body, including its final paragraph
    /// mark but not a separate story guard.
    pub body: Range<u32>,
}

impl WpsDocument {
    /// Read binary comment reference points and body ranges in main order.
    ///
    /// This does not modify the document, resolve an annotation bookmark to a
    /// selected range, or interpret reply and author metadata.
    ///
    /// # Errors
    /// Returns an error when the comment tables, story ranges or reference
    /// markers are inconsistent.
    pub fn read_binary_comments(&self) -> Result<Vec<BinaryComment>, WpsError> {
        let refs = self.table_block(4)?;
        let texts = self.table_block(5)?;
        let length = if self.fib.cslw > 7 {
            self.story_length(7, "ccpAtn")?
        } else {
            0
        };
        if length == 0 && refs.is_none() && texts.is_none() {
            return Ok(Vec::new());
        }
        let start = [(4, "ccpFtn"), (5, "ccpHdd")]
            .into_iter()
            .try_fold(self.fib.ccp_text, |offset, (field, name)| {
                offset.checked_add(self.story_length(field, name)?)
                    .ok_or_else(|| invalid("comment story offset overflow"))
            })?;
        start.checked_add(length)
            .filter(|end| *end <= self.clx.total_chars())
            .ok_or_else(|| invalid("comment story exceeds the piece table"))?;
        let comments = locations(
            refs.ok_or_else(|| invalid("missing comment reference table"))?,
            texts.ok_or_else(|| invalid("missing comment text table"))?,
            self.fib.ccp_text,
            start,
            length,
        )?;
        let units = resolve_units(self.container.require(STREAM_WORD_DOCUMENT)?, &self.clx)?;
        for comment in &comments {
            if units.get(comment.reference_cp as usize) != Some(&0x05)
                || units.get((comment.body.end - 1) as usize) != Some(&13)
            {
                return Err(invalid("invalid comment reference or paragraph end"));
            }
        }
        Ok(comments)
    }
}

fn locations(
    refs: &[u8], texts: &[u8], main: u32, start: u32, length: u32,
) -> Result<Vec<BinaryComment>, WpsError> {
    let count = (refs.len().checked_sub(4)
        .filter(|bytes| bytes.is_multiple_of(4 + ATRD_PRE10_SIZE))
        .ok_or_else(|| invalid("invalid comment reference table size"))?)
        / (4 + ATRD_PRE10_SIZE);
    if count == 0 || length == 0 {
        return Err(invalid("empty declared comment story"));
    }
    let end = start.checked_add(length).ok_or_else(|| invalid("comment story end overflow"))?;
    // The PLC's last reference CP is undefined. Keep only actual reference CPs.
    let refs = read_cps(&refs[..count * 4])?;
    if refs.iter().any(|&cp| cp >= main) || refs.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(invalid("unordered or out-of-range comment references"));
    }
    let boundary_bytes = (count + 1) * 4;
    if texts.len() != boundary_bytes && texts.len() != boundary_bytes + 4 {
        return Err(invalid("comment table counts differ"));
    }
    // Some writers append an extra CP outside the comment story, as in
    // FloatingPictures.doc. The first count + 1 CPs delimit actual bodies.
    let boundaries = read_cps(&texts[..boundary_bytes])?;
    if boundaries.first() != Some(&0)
        || boundaries.last().is_some_and(|&last| last > end - start)
        || boundaries.windows(2).any(|cp| cp[0] >= cp[1])
    {
        return Err(invalid("invalid comment body boundaries"));
    }

    Ok(refs.into_iter().zip(boundaries.windows(2)).map(|(reference_cp, cp)| {
        BinaryComment { reference_cp, body: start + cp[0]..start + cp[1] }
    }).collect())
}

fn invalid(message: &str) -> WpsError {
    WpsFormatError::Inconsistent(message.into()).into()
}

#[cfg(test)]
mod tests {
    use super::{BinaryComment, locations};

    fn parts(markers: &[u32], boundaries: &[u32]) -> (Vec<u8>, Vec<u8>) {
        let mut refs = markers.iter().flat_map(|value| value.to_le_bytes()).collect::<Vec<_>>();
        // Deliberately far outside the main story; not a reference.
        refs.extend(u32::MAX.to_le_bytes());
        refs.resize(refs.len() + markers.len() * 30, 0);
        let texts = boundaries.iter().flat_map(|value| value.to_le_bytes()).collect();
        (refs, texts)
    }

    #[test]
    fn comment_locations_ignore_only_the_extra_boundaries() {
        let (refs, text) = parts(&[4, 8], &[0, 2, 5, 99]);
        assert_eq!(
            locations(&refs, &text, 10, 15, 6).ok(),
            Some(vec![
                BinaryComment { reference_cp: 4, body: 15..17 },
                BinaryComment { reference_cp: 8, body: 17..20 },
            ])
        );
        assert_eq!(locations(&refs, &text[..12], 10, 15, 6).ok(),
            locations(&refs, &text, 10, 15, 6).ok());
        assert!(locations(&refs, &text, 8, 15, 6).is_err());
        assert!(locations(&refs, &text, 10, 15, 4).is_err());
        assert!(locations(&refs, &text, 10, u32::MAX - 2, 6).is_err());
        assert!(locations(&refs, &text[..8], 10, 15, 6).is_err());
        assert!(locations(&refs[..refs.len() - 1], &text, 10, 15, 6).is_err());

        let (refs, text) = parts(&[4, 4], &[0, 2, 5]);
        assert!(locations(&refs, &text, 10, 15, 6).is_err());
        let (refs, text) = parts(&[4, 8], &[0, 3, 2]);
        assert!(locations(&refs, &text, 10, 15, 6).is_err());
    }
}
