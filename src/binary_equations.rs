//! Inert discovery of legacy Equation objects referenced from main-story fields.

use std::{collections::BTreeMap, io::Cursor};

use crate::{WpsDocument, WpsError, WpsFormatError};
use crate::container::STREAM_WORD_DOCUMENT;
use crate::doc::resolve_units;
use crate::subdoc::read_cps;

const EQUATION3_CLSID: u128 = 0x0002ce03_0000_0000_c000_000000000046;
const MAIN_FIELDS: usize = 16;
const EMBED: u8 = 0x3a;
const ZOMBIE_EMBED: u8 = 0x02;
const HAS_SEPARATOR: u8 = 0x80;

/// A native binary equation's reference and storage metadata, not its content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BinaryEquationReference {
    /// UTF-16 CP of the EMBED field's separator in the main story.
    pub separator_cp: u32,
    /// Signed decimal ID used as the direct ObjectPool child's name after "_".
    pub storage_id: i32,
    /// Size of the Equation Native stream in bytes; the stream is not decoded.
    pub native_stream_len: u64,
}

pub(crate) fn references(
    original: &[u8],
    document: &WpsDocument,
) -> Result<Vec<BinaryEquationReference>, WpsError> {
    let (container, _) = crate::container::open_compound(Cursor::new(original))?;
    if !container.is_storage("/ObjectPool") {
        return Ok(Vec::new());
    }
    let mut equation_storages = BTreeMap::new();
    for entry in container.read_storage("/ObjectPool")? {
        if !entry.is_storage() || entry.clsid().as_u128() != EQUATION3_CLSID {
            continue;
        }
        let Some(id) = entry.name().strip_prefix('_').and_then(|name| name.parse::<i32>().ok())
        else {
            continue;
        };
        if entry.name() == format!("_{id}")
            && let Some(len) = storage_size(&container, id)?
        {
            equation_storages.insert(id, len);
        }
    }
    if equation_storages.is_empty() {
        return Ok(Vec::new());
    }
    let Some(fields) = document.table_block(MAIN_FIELDS)? else {
        return Ok(Vec::new());
    };
    let word = document.container.require(STREAM_WORD_DOCUMENT)?;
    let text = resolve_units(word, &document.clx)?;
    let main = text.get(..document.fib.ccp_text as usize)
        .ok_or_else(|| invalid("main story exceeds piece table"))?;
    let separators = embed_separators(fields, main)?;
    if separators.is_empty() {
        return Ok(Vec::new());
    }
    let formatting = document.formatting()?;
    let mut results = Vec::new();
    for cp in separators {
        let at = formatting.resolve_at(document, cp)?;
        if at.character_toggle(0x080a)? != Some(true)
            || at.character_toggle(0x0855)? != Some(true)
            || at.character_toggle(0x0856)? != Some(true)
        {
            continue;
        }
        let Some(location) = at.character.iter().rev().find(|op| op.opcode == 0x6a03) else {
            return Err(invalid("OLE field lacks a storage ID"));
        };
        let bytes: [u8; 4] = location.operand.as_slice().try_into()
            .map_err(|_| invalid("malformed OLE storage ID"))?;
        let id = i32::from_le_bytes(bytes);
        if let Some(&len) = equation_storages.get(&id) {
            results.push(BinaryEquationReference {
                separator_cp: cp,
                storage_id: id,
                native_stream_len: len,
            });
        }
    }
    Ok(results)
}

fn storage_size<F>(
    container: &cfb::CompoundFile<F>,
    id: i32,
) -> Result<Option<u64>, WpsError> {
    let root = format!("/ObjectPool/_{id}");
    if !container.is_storage(&root) || container.entry(&root)?.clsid().as_u128() != EQUATION3_CLSID {
        return Ok(None);
    }
    let stream = format!("{root}/Equation Native");
    if !container.is_stream(&stream) {
        return Ok(None);
    }
    let len = container.entry(stream)?.len();
    Ok((len != 0).then_some(len))
}

fn embed_separators(table: &[u8], main: &[u16]) -> Result<Vec<u32>, WpsError> {
    // Plcfld = (n + 1) four-byte CPs followed by n two-byte Fld records.
    // The final CP is not an entry and is not used to select fields.
    if table.len() < 4 || !(table.len() - 4).is_multiple_of(6) {
        return Err(invalid("invalid standard Plcfld size"));
    }
    let count = (table.len() - 4) / 6;
    let (positions, fields) = table.split_at((count + 1) * 4);
    let cps = read_cps(positions)?;
    let mut results = Vec::new();
    let mut stack = Vec::<(u8, Option<u32>)>::new();
    let mut prev = None;
    for (cp, &[raw, flags]) in cps.into_iter().zip(fields.as_chunks::<2>().0) {
        let code = raw & 0x1f;
        if prev.is_some_and(|prev| cp <= prev) || main.get(cp as usize) != Some(&u16::from(code)) {
            return Err(invalid("field CP disagrees with main-story controls"));
        }
        prev = Some(cp);
        match code {
            0x13 => stack.push((flags, None)),
            0x14 => {
                let (_, sep) = stack.last_mut().ok_or_else(|| invalid("orphan field separator"))?;
                if sep.replace(cp).is_some() {
                    return Err(invalid("duplicate field separator"));
                }
            }
            0x15 => {
                let (kind, sep) = stack.pop().ok_or_else(|| invalid("orphan field end"))?;
                if kind == EMBED && flags & (ZOMBIE_EMBED | HAS_SEPARATOR) == HAS_SEPARATOR
                    && let Some(cp) = sep
                {
                    results.push(cp);
                }
            }
            _ => return Err(invalid("unknown field control")),
        }
    }
    if !stack.is_empty() {
        return Err(invalid("unclosed main-story field"));
    }
    results.sort_unstable();
    Ok(results)
}

fn invalid(reason: &str) -> WpsError {
    WpsFormatError::Inconsistent(format!("binary equation reference: {reason}")).into()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn only_direct_equation_storages_with_matching_class_and_nonempty_stream_count() {
        let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
        for storage in ["_1", "_2", "_3", "_4", "_5", "wrapper", "wrapper/_6"] {
            let root = format!("/ObjectPool/{storage}");
            file.create_storage_all(&root).unwrap();
        }
        let equation = "0002ce03-0000-0000-c000-000000000046".parse().unwrap();
        for id in [1, 3, 4, 5] {
            file.set_storage_clsid(format!("/ObjectPool/_{id}"), equation).unwrap();
        }
        file.set_storage_clsid("/ObjectPool/wrapper/_6", equation).unwrap();
        for (name, payload) in [
            ("_1/Equation Native", &[1][..]),
            ("_2/Equation Native", &[1]),
            ("_4/Equation Native", &[]),
            ("_5/Wrong Name", &[1]),
            ("wrapper/_6/Equation Native", &[1]),
        ] {
            let mut stream = file.create_stream(format!("/ObjectPool/{name}")).unwrap();
            std::io::Write::write_all(&mut stream, payload).unwrap();
        }

        assert_eq!(storage_size(&file, 1).unwrap(), Some(1));
        for id in 2..=6 {
            assert_eq!(storage_size(&file, id).unwrap(), None, "{id}");
        }
    }

    #[test]
    fn main_field_parser_ignores_link_zombie_and_separator_flags() {
        let positions: [u32; 10] = [0, 2, 4, 6, 8, 10, 12, 14, 16, 19];
        let mut plc: Vec<u8> = positions.into_iter().flat_map(u32::to_le_bytes).collect();
        plc.extend([
            0x13, EMBED, 0x94, 0xff, 0x95, HAS_SEPARATOR,
            0x13, EMBED, 0x14, 0, 0x15, HAS_SEPARATOR | ZOMBIE_EMBED,
            0x13, 0x38, 0x14, 0, 0x15, HAS_SEPARATOR,
        ]);
        let mut text = [32; 19];
        for (index, code) in (0..9).map(|n| (n * 2, [0x13, 0x14, 0x15][n % 3])) {
            text[index] = code;
        }
        assert_eq!(embed_separators(&plc, &text).unwrap(), [2]);
        text[8] = 1;
        assert!(embed_separators(&plc, &text).is_err());
        assert!(embed_separators(&plc[..plc.len()-1], &text).is_err());
    }
}
