//! List definitions and overrides in binary Writer files.

use std::collections::HashMap;

use crate::{BinaryFormatting, Sprm, WpsDocument, WpsError, WpsFormatError, sprm};

const PLF_LST: usize = 0x49;
const PLF_LFO: usize = 0x4a;

/// Numbering format and modifiers for a binary list level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryListLevel {
    /// Default starting count stored in this level.
    pub start_at: i32,
    /// MS-OSHARED MSONFC numbering format code (0x17 for bullets).
    pub number_format: u8,
    /// Label justification code: 0 left, 1 center, 2 right.
    pub justification: u8,
    /// Whether inherited level numbers use legal numbering.
    pub legal: bool,
    /// Optional zero-based limit on the more significant levels that restart
    /// this level. An absent value restarts after any more significant level.
    pub restart_limit: Option<u8>,
    /// Suffix code: 0 tab, 1 space, 2 no suffix.
    pub suffix: u8,
    /// UTF-16 label template including the encoded placeholders.
    pub template: Vec<u16>,
    /// One-based template offsets of numbered placeholders in source order.
    pub number_offsets: Vec<u8>,
    /// Modifiers for the list paragraph.
    pub paragraph: Vec<Sprm>,
    /// Modifiers for the label, in source order.
    pub label: Vec<Sprm>,
}

/// The resolved list instance and its selected level for a paragraph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryListSelection<'a> {
    pub list_id: i32,
    /// One-based instance index in PlfLfo.
    pub instance: u16,
    /// Zero-based selected level.
    pub level_index: u8,
    pub level: &'a BinaryListLevel,
    /// Style slot explicitly bound to this level by the definition.
    pub paragraph_style: Option<u16>,
    /// Instance-specific starting count, when set.
    pub start_override: Option<i32>,
    /// Whether to preserve the paragraph's logical left and first-line indents.
    pub preserve_indent: bool,
}

/// Reusable snapshot of a binary document's list definitions and instances.
#[derive(Debug, Clone, Default)]
pub struct BinaryNumbering {
    definitions: HashMap<i32, ListDefinition>,
    instances: Vec<ListInstance>,
}

#[derive(Debug, Clone)]
struct ListDefinition {
    styles: [u16; 9],
    levels: Vec<BinaryListLevel>,
}

#[derive(Debug, Clone)]
struct ListInstance {
    list_id: i32,
    overrides: HashMap<u8, LevelOverride>,
}

#[derive(Debug, Clone)]
struct LevelOverride {
    start_at: Option<i32>,
    level: Option<BinaryListLevel>,
}

impl WpsDocument {
    /// Read stored numbering definitions and instance overrides. Obtain a
    /// paragraph's selectors through `Formatting::resolve_at` and pass the
    /// result to the snapshot's `resolve` method.
    ///
    /// # Errors
    /// Returns an error for truncated or inconsistent numbering records.
    pub fn read_numbering(&self) -> Result<BinaryNumbering, WpsError> {
        let mut result = BinaryNumbering::default();
        let overrides = self.table_block(PLF_LFO)?;
        if let Some(bytes) = overrides {
            result.instances = instances(bytes)?;
        }
        if let Some(headers) = self.table_block(PLF_LST)? {
            let lst_end = table_offset(self, PLF_LST)? + headers.len();
            let upper = if overrides.is_some() {
                let lfo_start = table_offset(self, PLF_LFO)?;
                if lfo_start >= lst_end {
                    lfo_start
                } else {
                    self.table.bytes().len()
                }
            } else {
                self.table.bytes().len()
            };
            // lcbPlfLst covers the headers only. LVLs follow those headers
            // in the table stream, in definition order.
            let levels = self
                .table
                .bytes()
                .get(lst_end..upper)
                .ok_or_else(truncated)?;
            result.definitions = definitions(headers, levels)?;
        }
        Ok(result)
    }
}

impl BinaryNumbering {
    pub(crate) fn level_for(
        &self,
        instance: u16,
        index: usize,
    ) -> Option<(&BinaryListLevel, Option<i32>)> {
        let instance = self.instances.get(usize::from(instance.checked_sub(1)?))?;
        let definition = self.definitions.get(&instance.list_id)?;
        instance.level(definition, index)
    }

    /// Look up the selected list instance and level from already-composed
    /// paragraph modifiers, with direct formatting taking precedence.
    ///
    /// # Errors
    /// Returns an error for an invalid index or an absent referenced level.
    pub fn resolve(
        &self,
        formatting: &BinaryFormatting,
    ) -> Result<Option<BinaryListSelection<'_>>, WpsError> {
        let last = |opcode| {
            formatting
                .paragraph
                .iter()
                .rev()
                .find(|op| op.opcode == opcode)
        };
        let selector = last(0x460b)
            .and_then(|op| op.operand.first_chunk::<2>())
            .map_or(0, |raw| i16::from_le_bytes(*raw));
        let level_index = last(0x260a)
            .and_then(|op| op.operand.first())
            .copied()
            .unwrap_or(0);
        if selector == 0 || selector == -2047 || level_index == 0x0c {
            return Ok(None);
        }
        let instance = selector.unsigned_abs();
        if instance > 0x07fe || level_index >= 9 {
            return Err(invalid("invalid binary list selectors"));
        }
        let entry = self
            .instances
            .get(usize::from(instance - 1))
            .ok_or_else(|| invalid("paragraph references a missing list instance"))?;
        let definition = self
            .definitions
            .get(&entry.list_id)
            .ok_or_else(|| invalid("list instance references a missing definition"))?;
        let (level, start_override) = entry
            .level(definition, usize::from(level_index))
            .ok_or_else(|| invalid("paragraph references a missing list level"))?;
        let style = definition.styles[usize::from(level_index)];
        Ok(Some(BinaryListSelection {
            list_id: entry.list_id,
            instance,
            level_index,
            level,
            paragraph_style: (style != 0x0fff).then_some(style),
            start_override,
            preserve_indent: selector < 0,
        }))
    }
}

impl ListInstance {
    fn level<'a>(
        &'a self,
        definition: &'a ListDefinition,
        index: usize,
    ) -> Option<(&'a BinaryListLevel, Option<i32>)> {
        let adjustment = self.overrides.get(&u8::try_from(index).ok()?);
        let level = adjustment
            .and_then(|entry| entry.level.as_ref())
            .or_else(|| definition.levels.get(index))?;
        Some((level, adjustment.and_then(|entry| entry.start_at)))
    }
}

fn table_offset(doc: &WpsDocument, index: usize) -> Result<usize, WpsError> {
    let word = doc
        .container
        .require(crate::container::STREAM_WORD_DOCUMENT)?;
    let at = doc.fib.rg_fc_lcb_offset + index * 8;
    let mut value = word.get(at..).ok_or_else(truncated)?;
    Ok(u32::from_le_bytes(*array(&mut value)?) as usize)
}

fn definitions(
    mut raw: &[u8],
    mut levels: &[u8],
) -> Result<HashMap<i32, ListDefinition>, WpsError> {
    let count = u16::from_le_bytes(*array(&mut raw)?) as usize;
    if count > i16::MAX as usize || count * 28 != raw.len() {
        return Err(invalid("invalid PlfLst size"));
    }
    let mut result = HashMap::with_capacity(count);
    for _ in 0..count {
        let header = array::<28>(&mut raw)?;
        let id = i32::from_le_bytes([header[0], header[1], header[2], header[3]]);
        let styles = std::array::from_fn(|index| {
            let at = 8 + index * 2;
            u16::from_le_bytes([header[at], header[at + 1]])
        });
        let count = if header[26] & 1 != 0 { 1 } else { 9 };
        let levels = (0..count)
            .map(|_| read_level(&mut levels))
            .collect::<Result<_, _>>()?;
        if result
            .insert(id, ListDefinition { styles, levels })
            .is_some()
        {
            return Err(invalid("duplicated binary list ID"));
        }
    }
    Ok(result)
}

fn instances(mut raw: &[u8]) -> Result<Vec<ListInstance>, WpsError> {
    let count = u32::from_le_bytes(*array(&mut raw)?) as usize;
    if count > raw.len() / 20 {
        return Err(truncated());
    }
    let mut headers = take(&mut raw, count * 16)?;
    let mut result = Vec::with_capacity(count);
    for _ in 0..count {
        let header = array::<16>(&mut headers)?;
        let list_id = i32::from_le_bytes([header[0], header[1], header[2], header[3]]);
        let override_count = usize::from(header[12]);
        take(&mut raw, 4)?; // LFOData.cp.
        let mut overrides = HashMap::with_capacity(override_count);
        for _ in 0..override_count {
            let override_bytes = array::<8>(&mut raw)?;
            let flags = override_bytes[4];
            let index = flags & 0x0f;
            let level = if flags & 0x20 != 0 {
                Some(read_level(&mut raw)?)
            } else {
                None
            };
            let start_at = (flags & 0x10 != 0).then(|| {
                level.as_ref().map_or_else(
                    || {
                        i32::from_le_bytes([
                            override_bytes[0],
                            override_bytes[1],
                            override_bytes[2],
                            override_bytes[3],
                        ])
                    },
                    |level| level.start_at,
                )
            });
            if index > 8
                || overrides
                    .insert(index, LevelOverride { start_at, level })
                    .is_some()
            {
                return Err(invalid("invalid or duplicate binary list level override"));
            }
        }
        result.push(ListInstance { list_id, overrides });
    }
    Ok(result)
}

fn read_level(raw: &mut &[u8]) -> Result<BinaryListLevel, WpsError> {
    let header = array::<28>(raw)?;
    let paragraph = sprm::parse(take(raw, usize::from(header[25]))?)?;
    let label = sprm::parse(take(raw, usize::from(header[24]))?)?;
    let count = usize::from(u16::from_le_bytes(*array(raw)?));
    let template = take(raw, count * 2)?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|unit| u16::from_le_bytes(*unit))
        .collect();
    let number_offsets = header[6..15]
        .iter()
        .copied()
        .take_while(|&offset| offset != 0)
        .collect();
    Ok(BinaryListLevel {
        start_at: i32::from_le_bytes([header[0], header[1], header[2], header[3]]),
        number_format: header[4],
        justification: header[5] & 3,
        legal: header[5] & 4 != 0,
        restart_limit: (header[5] & 8 != 0).then_some(header[26]),
        suffix: header[15],
        template,
        number_offsets,
        paragraph,
        label,
    })
}

fn take<'a>(raw: &mut &'a [u8], len: usize) -> Result<&'a [u8], WpsError> {
    let (head, rest) = raw.split_at_checked(len).ok_or_else(truncated)?;
    *raw = rest;
    Ok(head)
}

fn array<'a, const N: usize>(raw: &mut &'a [u8]) -> Result<&'a [u8; N], WpsError> {
    let (head, rest) = raw.split_first_chunk::<N>().ok_or_else(truncated)?;
    *raw = rest;
    Ok(head)
}

fn invalid(what: &str) -> WpsError {
    WpsFormatError::Inconsistent(what.into()).into()
}

fn truncated() -> WpsError {
    WpsFormatError::Truncated("binary list formatting".into()).into()
}
