//! Updates to an OOXML Writer package without re-encoding unrelated entries.

use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap},
    ops::Range,
    sync::Arc,
};

use crate::dps::{append_zip_entry, crc32, find_eocd, inflate, read_u16, read_u32};
use crate::format::xml_text;
use crate::{App, Payload, WpsError, WpsFormatError, identify};

#[derive(Debug)]
struct Part<'a> {
    central: &'a [u8],
    local: Range<usize>,
    data_start: usize,
}

#[derive(Debug, Clone)]
pub(crate) enum PartChange {
    Put(Arc<[u8]>),
    Remove,
}

/// An OOXML Writer package with its original entries and pending changes.
///
/// Part names are package paths such as `word/styles.xml`, without a leading
/// slash. Custom paths are available through [`Self::part_names`].
#[derive(Debug)]
pub struct OoxmlWriter<'a> {
    input: &'a [u8],
    eocd: usize,
    parts: Vec<(&'a str, Part<'a>)>,
    names: HashMap<&'a str, usize>,
    local_order: Vec<usize>,
    pub(crate) changes: BTreeMap<String, PartChange>,
}

impl<'a> OoxmlWriter<'a> {
    /// Read the archive index and verify that the file is an OOXML Writer package.
    ///
    /// # Errors
    ///
    /// Returns an error for another document type, an inconsistent directory,
    /// unsupported ZIP64 or a multi-disk archive.
    pub fn from_bytes(input: &'a [u8]) -> Result<Self, WpsError> {
        let format = identify(input)?;
        if (format.app, format.payload) != (App::Writer, Payload::Ooxml) {
            return Err(WpsError::Unsupported(
                "expected a Writer OOXML package".into(),
            ));
        }
        let eocd = find_eocd(input).ok_or_else(|| truncated("ZIP directory"))?;
        let count = read_u16(input, eocd + 10)?;
        let size = read_u32(input, eocd + 12)?;
        let start = read_u32(input, eocd + 16)?;
        if count == u16::MAX
            || start == u32::MAX
            || size == u32::MAX
            || read_u16(input, eocd + 4)? != 0
            || read_u16(input, eocd + 6)? != 0
            || read_u16(input, eocd + 8)? != count
        {
            return Err(WpsError::Unsupported(
                "ZIP64 or multi-disk OOXML package".into(),
            ));
        }
        if (start as usize).checked_add(size as usize) != Some(eocd) {
            return Err(truncated("ZIP directory span"));
        }
        let mut tail = &input[start as usize..eocd];
        let mut parts = Vec::with_capacity(count as usize);
        let mut names = HashMap::with_capacity(count as usize);
        for index in 0..count as usize {
            if read_u32(tail, 0)? != 0x0201_4b50 || read_u16(tail, 34)? != 0 {
                return Err(truncated("central directory entry"));
            }
            let name_end = 46 + read_u16(tail, 28)? as usize;
            let end = name_end + read_u16(tail, 30)? as usize + read_u16(tail, 32)? as usize;
            let (central, remaining) = tail
                .split_at_checked(end)
                .ok_or_else(|| truncated("central directory entry"))?;
            tail = remaining;
            let name = std::str::from_utf8(&central[46..name_end])
                .map_err(|_| WpsError::Unsupported("non-UTF-8 OOXML part name".into()))?;
            if names.insert(name, index).is_some() {
                return Err(
                    WpsFormatError::Inconsistent(format!("duplicate ZIP part {name}")).into(),
                );
            }
            let local_start = read_u32(central, 42)? as usize;
            let local = input
                .get(local_start..start as usize)
                .ok_or_else(|| truncated("local ZIP record"))?;
            if read_u32(local, 0)? != 0x0403_4b50 {
                return Err(truncated("local ZIP header"));
            }
            let local_name_end = 30 + read_u16(local, 26)? as usize;
            if local.get(30..local_name_end) != Some(name.as_bytes())
                || read_u16(local, 6)? != read_u16(central, 8)?
                || read_u16(local, 8)? != read_u16(central, 10)?
            {
                return Err(WpsFormatError::Inconsistent(format!(
                    "ZIP header mismatch for {name}"
                ))
                .into());
            }
            let header_len = local_name_end + read_u16(local, 28)? as usize;
            let compressed = read_u32(central, 20)?;
            if compressed == u32::MAX || read_u32(central, 24)? == u32::MAX {
                return Err(WpsError::Unsupported("ZIP64 part".into()));
            }
            let data_start = local_start
                .checked_add(header_len)
                .ok_or_else(|| truncated("local ZIP header"))?;
            let data_end = data_start
                .checked_add(compressed as usize)
                .ok_or_else(|| truncated("ZIP part payload"))?;
            if data_end > start as usize {
                return Err(truncated("ZIP part payload"));
            }
            parts.push((
                name,
                Part {
                    central,
                    local: local_start..data_end,
                    data_start,
                },
            ));
        }
        if !tail.is_empty() {
            return Err(WpsError::Unsupported("extra ZIP directory records".into()));
        }
        let mut local_order: Vec<_> = (0..parts.len()).collect();
        local_order.sort_by_key(|&index| parts[index].1.local.start);
        let mut next_start = start as usize;
        for &index in local_order.iter().rev() {
            let part = &mut parts[index].1;
            if part.local.end > next_start {
                return Err(
                    WpsFormatError::Inconsistent("overlapping local ZIP records".into()).into(),
                );
            }
            part.local.end = next_start;
            next_start = part.local.start;
        }
        Ok(Self {
            input,
            eocd,
            parts,
            names,
            local_order,
            changes: BTreeMap::new(),
        })
    }

    /// Names in package order, followed by additions in lexical order.
    pub fn part_names(&self) -> impl Iterator<Item = &str> + '_ {
        self.parts
            .iter()
            .filter_map(|(name, _)| {
                (!matches!(self.changes.get(*name), Some(PartChange::Remove))).then_some(*name)
            })
            .chain(self.changes.iter().filter_map(|(name, change)| {
                (matches!(change, PartChange::Put(_)) && !self.names.contains_key(name.as_str()))
                    .then_some(name.as_str())
            }))
    }

    /// Read a part's current bytes, decompressing only that part if necessary.
    ///
    /// # Errors
    ///
    /// Returns an error for a missing part, an unsupported compression method,
    /// encryption or a size/checksum discrepancy.
    pub fn read_part(&self, name: &str) -> Result<Cow<'_, [u8]>, WpsError> {
        match self.changes.get(name) {
            Some(PartChange::Put(updated)) => Ok(Cow::Borrowed(updated)),
            Some(PartChange::Remove) => Err(WpsFormatError::MissingStream(name.into()).into()),
            None => self.read_original(name),
        }
    }

    /// Replace the payload of an existing part. The caller supplies its format.
    ///
    /// # Errors
    ///
    /// Returns an error for signed packages, missing parts, directory entries,
    /// or a target that cannot be read and verified.
    pub fn replace_part(&mut self, name: &str, payload: Vec<u8>) -> Result<(), WpsError> {
        if name.ends_with('/') {
            return Err(WpsError::Write("cannot replace a directory entry".into()));
        }
        if self.read_part(name)?.as_ref() == payload {
            return Ok(());
        }
        self.require_unsigned()?;
        self.stage_part(name, payload)
    }

    pub(crate) fn require_unsigned(&self) -> Result<(), WpsError> {
        const SIGNATURE: &str = "openxmlformats-package.digital-signature";
        let manifest = self.read_original("[Content_Types].xml")?;
        let signed_manifest = xml_text(&manifest)?
            .to_ascii_lowercase()
            .contains(SIGNATURE);
        let mut signed_relationships = false;
        for name in self
            .names
            .keys()
            .filter(|name| name.eq_ignore_ascii_case("_rels/.rels"))
        {
            if xml_text(&self.read_original(name)?)?
                .contains("/relationships/digital-signature/origin")
            {
                signed_relationships = true;
                break;
            }
        }
        if signed_manifest || signed_relationships {
            return Err(WpsError::Write(
                "editing would invalidate the OOXML signature".into(),
            ));
        }
        Ok(())
    }

    pub(crate) fn stage_part(&mut self, name: &str, payload: Vec<u8>) -> Result<(), WpsError> {
        let _ = classic_size(payload.len())?;
        if self.names.contains_key(name) && self.read_original(name)?.as_ref() == payload {
            self.changes.remove(name);
        } else {
            self.changes
                .insert(name.into(), PartChange::Put(payload.into()));
        }
        Ok(())
    }

    pub(crate) fn stage_removal(&mut self, name: &str) {
        if self.names.contains_key(name) {
            self.changes.insert(name.into(), PartChange::Remove);
        } else {
            self.changes.remove(name);
        }
    }

    pub(crate) fn exists(&self, name: &str) -> bool {
        match self.changes.get(name) {
            Some(PartChange::Put(_)) => true,
            Some(PartChange::Remove) => false,
            None => self.names.contains_key(name),
        }
    }

    pub(crate) fn has_original(&self, name: &str) -> bool {
        self.names.contains_key(name)
    }

    /// Select one XML element using its parsed namespace, name and context,
    /// then replace the original spelling of that element.
    ///
    /// The edit preserves all source bytes outside the selected element,
    /// including namespace prefixes and comment placement. The callback gets
    /// the original snippet so it can preserve extension markup within it.
    /// UTF-8 and BOM-marked UTF-16 retain their input encoding and byte order.
    ///
    /// # Errors
    ///
    /// Returns an error when zero or multiple elements match, the XML fails
    /// to parse before or after the edit, or replacement of the part fails.
    pub fn edit_xml_element(
        &mut self,
        part: &str,
        mut select: impl FnMut(roxmltree::Node<'_, '_>) -> bool,
        edit: impl FnOnce(&str) -> String,
    ) -> Result<(), WpsError> {
        let original = self.read_part(part)?;
        let source = xml_text(&original)?;
        let doc = roxmltree::Document::parse(&source).map_err(xml_error)?;
        let mut matches = doc
            .descendants()
            .filter(|node| node.is_element() && select(*node));
        let node = matches
            .next()
            .ok_or_else(|| WpsError::Write("no matching XML element".into()))?;
        if matches.next().is_some() {
            return Err(WpsError::Write("multiple matching XML elements".into()));
        }
        let range = node.range();
        let replacement = edit(&source[range.clone()]);
        let mut updated = source.into_owned();
        updated.replace_range(range, &replacement);
        roxmltree::Document::parse(&updated).map_err(xml_error)?;
        self.replace_part(part, encode_xml(&original, updated))
    }

    /// Export the package, copying untouched local records verbatim.
    ///
    /// Unmodified central-directory entries retain their metadata except for
    /// relocated local offsets. The original archive is returned for a no-op.
    ///
    /// # Errors
    ///
    /// Returns an error when the resulting package would require ZIP64.
    pub fn to_bytes(&self) -> Result<Cow<'a, [u8]>, WpsError> {
        if self.changes.is_empty() {
            return Ok(Cow::Borrowed(self.input));
        }
        let first = self.local_order[0];
        let mut output = self.input[..self.parts[first].1.local.start].to_vec();
        let mut central: Vec<_> = self
            .parts
            .iter()
            .map(|(_, part)| part.central.to_vec())
            .collect();
        for &index in &self.local_order {
            let (name, part) = &self.parts[index];
            let change = self.changes.get(*name);
            if matches!(change, Some(PartChange::Remove)) {
                central[index].clear();
                continue;
            }
            let record = &mut central[index];
            set_u32(record, 42, classic_size(output.len())?);
            if let Some(PartChange::Put(payload)) = change {
                let mut header = self.input[part.local.start..part.data_start].to_vec();
                let flags = read_u16(record, 8)? & !8; // sizes now in the header
                record[8..10].copy_from_slice(&flags.to_le_bytes());
                header[6..8].copy_from_slice(&flags.to_le_bytes());
                let compressed: Cow<'_, [u8]> = if read_u16(record, 10)? == 0 {
                    Cow::Borrowed(payload)
                } else {
                    Cow::Owned(miniz_oxide::deflate::compress_to_vec(payload, 6))
                };
                for (offset, value) in [
                    (0, crc32(payload)),
                    (4, classic_size(compressed.len())?),
                    (8, classic_size(payload.len())?),
                ] {
                    set_u32(record, 16 + offset, value);
                    set_u32(&mut header, 14 + offset, value);
                }
                output.extend(header);
                output.extend_from_slice(&compressed);
            } else {
                output.extend_from_slice(&self.input[part.local.clone()]);
            }
        }
        let mut added_central = Vec::new();
        for (name, change) in &self.changes {
            if self.names.contains_key(name.as_str()) {
                continue;
            }
            if let PartChange::Put(payload) = change {
                let _ = classic_size(output.len())?;
                append_zip_entry(&mut output, &mut added_central, name, payload, false);
            }
        }
        let directory_at = classic_size(output.len())?;
        for record in central {
            output.extend(record);
        }
        output.extend(added_central);
        let size = classic_size(output.len())? - directory_at;
        let mut eocd = self.input[self.eocd..].to_vec();
        let count = u16::try_from(self.part_names().count())
            .ok()
            .filter(|&n| n < u16::MAX)
            .ok_or_else(|| WpsError::Write("export would require ZIP64".into()))?;
        eocd[8..10].copy_from_slice(&count.to_le_bytes());
        eocd[10..12].copy_from_slice(&count.to_le_bytes());
        set_u32(&mut eocd, 12, size);
        set_u32(&mut eocd, 16, directory_at);
        output.extend(eocd);
        Ok(Cow::Owned(output))
    }

    fn read_original(&self, name: &str) -> Result<Cow<'a, [u8]>, WpsError> {
        let index = self
            .names
            .get(name)
            .copied()
            .ok_or_else(|| WpsFormatError::MissingStream(name.into()))?;
        let part = &self.parts[index].1;
        if read_u16(part.central, 8)? & 1 != 0 {
            return Err(WpsError::Encrypted(name.into()));
        }
        let compressed = read_u32(part.central, 20)? as usize;
        let size = read_u32(part.central, 24)? as usize;
        let bytes = &self.input[part.data_start..part.data_start + compressed];
        let payload = match read_u16(part.central, 10)? {
            0 if compressed == size => Cow::Borrowed(bytes),
            0 => return Err(truncated(name)),
            8 => Cow::Owned(inflate(bytes, size)?),
            method => {
                return Err(WpsError::Unsupported(format!(
                    "ZIP compression method {method}"
                )));
            }
        };
        if crc32(&payload) != read_u32(part.central, 16)? {
            return Err(WpsFormatError::Inconsistent(format!("CRC mismatch for {name}")).into());
        }
        Ok(payload)
    }
}

pub(crate) fn encode_xml(original: &[u8], updated: String) -> Vec<u8> {
    if original.starts_with(&[0xff, 0xfe]) || original.starts_with(&[0xfe, 0xff]) {
        let mut payload = original[..2].to_vec();
        let big_endian = original[0] == 0xfe;
        for unit in updated.encode_utf16() {
            let bytes = if big_endian {
                unit.to_be_bytes()
            } else {
                unit.to_le_bytes()
            };
            payload.extend_from_slice(&bytes);
        }
        payload
    } else if original.starts_with(&[0xef, 0xbb, 0xbf]) {
        [&original[..3], updated.as_bytes()].concat()
    } else {
        updated.into_bytes()
    }
}

fn truncated(label: &str) -> WpsError {
    WpsFormatError::Truncated(label.into()).into()
}

fn classic_size(value: usize) -> Result<u32, WpsError> {
    u32::try_from(value)
        .ok()
        .filter(|&n| n < u32::MAX)
        .ok_or_else(|| WpsError::Write("export would require ZIP64".into()))
}

fn set_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn xml_error(error: roxmltree::Error) -> WpsError {
    WpsFormatError::Inconsistent(format!("OOXML XML: {error}")).into()
}
