//! Floating anchors in the MS-DOC main and header stories.

use std::{collections::BTreeMap, ops::Range};

use crate::float_layout::{
    AnchorOffset, AnchorPosition, EmuRect, FloatingAnchor, PlacedFloat, WrapInsets, WrapMode,
    WrapSide,
};
use crate::{WpsDocument, WpsError, WpsFormatError};

mod groups;
pub use groups::{BinaryGroupShape, BinaryShapeGroup, OfficeArtBounds, PositionedGroupShape};

const TWIP: i64 = 635;
const SPA_SIZE: usize = 26;
const DRAWING_GROUP: u16 = 0xf000;
const DRAWING: u16 = 0xf002;
const SHAPE: u16 = 0xf004;
const SHAPE_ID: u16 = 0xf00a;

/// Story containing the binary floating shape's text anchor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum BinaryAnchorStory {
    Main,
    Header,
}

/// Binary floating anchor and geometry in the shared EMU layout model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryFloatingAnchor {
    /// Global UTF-16 position in the piece table.
    pub cp: u32,
    /// Header includes both headers and footers.
    pub story: BinaryAnchorStory,
    pub shape_id: u32,
    /// Original Spa coordinates relative to its origin, in twips.
    pub bounds_twips: (i32, i32, i32, i32),
    pub anchor_locked: bool,
    pub horizontal: AnchorPosition,
    pub vertical: AnchorPosition,
    pub mode: WrapMode,
    pub side: WrapSide,
    pub distances: WrapInsets,
    /// Contour normalized to the same 21600-unit space as OOXML anchors.
    pub polygon: Vec<(i64, i64)>,
    pub behind_text: bool,
    pub allow_overlap: bool,
    pub layout_in_cell: bool,
    /// Shape order inside the story's OfficeArt drawing.
    pub stacking_order: Option<u32>,
}

impl BinaryFloatingAnchor {
    /// Place a binary anchor using the resolved reference rectangles.
    /// Returns no object if the reference or object dimensions are invalid.
    #[must_use]
    pub fn place(
        &self,
        horizontal: EmuRect,
        vertical: EmuRect,
        odd_page: bool,
    ) -> Option<PlacedFloat> {
        let (left, top, right, bottom) = self.bounds_twips;
        FloatingAnchor {
            xml_range: 0..0,
            paragraph_range: None,
            id: Some(self.shape_id),
            name: None,
            extent: (
                (i64::from(right) - i64::from(left)) * TWIP,
                (i64::from(bottom) - i64::from(top)) * TWIP,
            ),
            horizontal: Some(self.horizontal.clone()),
            vertical: Some(self.vertical.clone()),
            simple_position: None,
            mode: self.mode,
            side: self.side,
            distances: self.distances,
            effects: WrapInsets::default(),
            polygon: self.polygon.clone(),
            behind_text: self.behind_text,
            allow_overlap: self.allow_overlap,
            layout_in_cell: self.layout_in_cell,
            stacking_order: self.stacking_order,
        }
        .place(horizontal, vertical, odd_page)
    }
}

impl WpsDocument {
    /// Read binary Writer shapes anchored in the main, header or footer story.
    /// Shapes with no OfficeArt contour use their stored Spa rectangle.
    /// # Errors
    /// Returns an error for invalid story positions or truncated drawing records.
    pub fn read_binary_floating_anchors(&self) -> Result<Vec<BinaryFloatingAnchor>, WpsError> {
        let mut anchors = Vec::new();
        if let Some(plc) = self.table_block(40)? {
            read_plc(
                plc,
                BinaryAnchorStory::Main,
                0..self.fib.ccp_text,
                &mut anchors,
            )?;
        }
        if let Some(plc) = self.table_block(41)? {
            read_plc(
                plc,
                BinaryAnchorStory::Header,
                self.header_story_range()?,
                &mut anchors,
            )?;
        }
        if !anchors.is_empty()
            && let Some(art) = self.table_block(50)?
        {
            enrich_anchors(art, &mut anchors)?;
        }
        Ok(anchors)
    }
}

fn read_plc(
    plc: &[u8],
    story: BinaryAnchorStory,
    story_range: Range<u32>,
    anchors: &mut Vec<BinaryFloatingAnchor>,
) -> Result<(), WpsError> {
    if plc.len() < 4 || !(plc.len() - 4).is_multiple_of(4 + SPA_SIZE) {
        return Err(invalid("invalid PlcfSpa length"));
    }
    let count = (plc.len() - 4) / (4 + SPA_SIZE);
    let (cps, records) = plc.split_at((count + 1) * 4);
    let mut previous = None;
    for (cp, record) in cps.as_chunks::<4>().0.iter().zip(records.as_chunks::<SPA_SIZE>().0) {
        let cp = le32(cp);
        if cp >= story_range.end - story_range.start || previous.is_some_and(|prior| cp <= prior) {
            return Err(invalid("invalid PlcfSpa anchor position"));
        }
        previous = Some(cp);
        let [left, top, right, bottom] = [4, 8, 12, 16].map(|at| le32(&record[at..]) as i32);
        let flags = le16(&record[20..]);
        let mode = match (flags >> 5) & 15 {
            0 | 2 => WrapMode::Square,
            1 => WrapMode::TopBottom,
            3 => WrapMode::None,
            4 => WrapMode::Tight,
            5 => WrapMode::Through,
            _ => return Err(invalid("invalid Spa wrapping mode")),
        };
        let side = if matches!(mode, WrapMode::None | WrapMode::TopBottom) {
            WrapSide::Both
        } else {
            match (flags >> 9) & 15 {
                0 => WrapSide::Both,
                1 => WrapSide::Left,
                2 => WrapSide::Right,
                3 => WrapSide::Largest,
                _ => return Err(invalid("invalid Spa wrapping side")),
            }
        };
        anchors.push(BinaryFloatingAnchor {
            cp: story_range.start + cp,
            story,
            shape_id: le32(record),
            bounds_twips: (left, top, right, bottom),
            anchor_locked: flags & 0x8000 != 0,
            horizontal: spa_position((flags >> 1) & 3, left, true),
            vertical: spa_position((flags >> 3) & 3, top, false),
            mode,
            side,
            distances: WrapInsets {
                left: 114300,
                right: 114300,
                ..WrapInsets::default()
            },
            polygon: Vec::new(),
            behind_text: mode == WrapMode::None && flags & 0x4000 != 0,
            allow_overlap: true,
            layout_in_cell: true,
            stacking_order: None,
        });
    }
    Ok(())
}

fn spa_position(relative: u16, offset: i32, horizontal: bool) -> AnchorPosition {
    let frames = reference_frames(horizontal);
    AnchorPosition {
        relative_from: frames
            .get(usize::from(relative))
            .unwrap_or(&frames[2])
            .to_string(),
        offset: AnchorOffset::Emu(i64::from(offset) * TWIP),
    }
}

fn reference_frames(horizontal: bool) -> [&'static str; 4] {
    if horizontal {
        ["margin", "page", "column", "character"]
    } else {
        ["margin", "page", "paragraph", "line"]
    }
}

#[derive(Clone, Copy)]
struct ArtRecord<'a> {
    kind: u16,
    version_instance: u16,
    bytes: &'a [u8],
}

fn art_record<'a>(bytes: &mut &'a [u8]) -> Result<ArtRecord<'a>, WpsError> {
    let (header, body) = bytes.split_at_checked(8).ok_or_else(truncated_art)?;
    let (record, rest) = body
        .split_at_checked(le32(&header[4..]) as usize)
        .ok_or_else(truncated_art)?;
    *bytes = rest;
    Ok(ArtRecord {
        kind: le16(&header[2..]),
        version_instance: le16(header),
        bytes: record,
    })
}

fn enrich_anchors(mut bytes: &[u8], anchors: &mut [BinaryFloatingAnchor]) -> Result<(), WpsError> {
    let group = art_record(&mut bytes)?;
    if group.kind != DRAWING_GROUP {
        return Err(invalid("missing OfficeArtDggContainer"));
    }
    let mut defaults = ShapeProperties::default();
    read_shape_properties(group.bytes, &mut defaults)?;
    let mut by_id = BTreeMap::new();
    for anchor in anchors {
        if by_id
            .insert((anchor.story, anchor.shape_id), anchor)
            .is_some()
        {
            return Err(invalid("duplicate shape ID in PlcfSpa story"));
        }
    }
    while let Some((&label, rest)) = bytes.split_first() {
        bytes = rest;
        let drawing = art_record(&mut bytes)?;
        let story = match label {
            0 => BinaryAnchorStory::Main,
            1 => BinaryAnchorStory::Header,
            _ => continue,
        };
        if drawing.kind != DRAWING {
            return Err(invalid("missing OfficeArtDgContainer"));
        }
        let mut pending = vec![drawing.bytes];
        let mut order = 0;
        while let Some(current) = pending.last_mut() {
            if current.is_empty() {
                pending.pop();
                continue;
            }
            let record = art_record(current)?;
            if record.kind == SHAPE {
                let mut children = record.bytes;
                while !children.is_empty() {
                    let child = art_record(&mut children)?;
                    if child.kind == SHAPE_ID {
                        let id = child.bytes.first_chunk::<4>().ok_or_else(truncated_art)?;
                        if let Some(anchor) = by_id.get_mut(&(story, u32::from_le_bytes(*id))) {
                            let mut properties = defaults.clone();
                            read_shape_properties(record.bytes, &mut properties)?;
                            properties.apply(anchor);
                            anchor.stacking_order = Some(order);
                        }
                        order += 1;
                        break;
                    }
                }
            } else if record.version_instance & 15 == 15 {
                pending.push(record.bytes);
            }
        }
    }
    Ok(())
}

#[derive(Clone, Default)]
struct ShapeProperties {
    values: BTreeMap<u16, u32>,
    polygon: Vec<(i64, i64)>,
}

fn read_shape_properties(mut bytes: &[u8], props: &mut ShapeProperties) -> Result<(), WpsError> {
    while !bytes.is_empty() {
        let record = art_record(&mut bytes)?;
        if !matches!(record.kind, 0xf00b | 0xf121 | 0xf122) {
            continue;
        }
        let entries_len = usize::from(record.version_instance >> 4) * 6;
        let (entries, mut extra) = record
            .bytes
            .split_at_checked(entries_len)
            .ok_or_else(truncated_art)?;
        for entry in entries.as_chunks::<6>().0 {
            let flags = le16(entry);
            let id = flags & 0x3fff;
            let value = le32(&entry[2..]);
            if flags & 0x8000 != 0 {
                let (data, rest) = extra
                    .split_at_checked(value as usize)
                    .ok_or_else(truncated_art)?;
                if id == 0x0383 {
                    props.polygon = read_polygon(data)?;
                }
                extra = rest;
            } else if matches!(id, 0x0140..=0x0143 | 0x0384..=0x0387 | 0x038f..=0x0392 | 0x03bf) {
                if id == 0x03bf {
                    let use_bits = value >> 16;
                    let previous = props.values.get(&id).copied().unwrap_or(0);
                    let merged = (previous & !use_bits) | (value & use_bits) | (value & 0xffff0000);
                    props.values.insert(id, merged);
                } else {
                    props.values.insert(id, value);
                }
            } else if id == 0x0383 && value == 0 {
                props.polygon.clear();
            }
        }
    }
    Ok(())
}

fn read_polygon(bytes: &[u8]) -> Result<Vec<(i64, i64)>, WpsError> {
    let (header, points) = bytes.split_at_checked(6).ok_or_else(truncated_art)?;
    let size = match le16(&header[4..]) {
        8 => 8,
        4 | 0xfff0 => 4,
        _ => return Err(invalid("invalid OfficeArt wrap vertex size")),
    };
    let count = usize::from(le16(header));
    let points = points.get(..count * size).ok_or_else(truncated_art)?;
    Ok(points
        .chunks_exact(size)
        .map(|point| {
            if size == 8 {
                (
                    i64::from(le32(point) as i32),
                    i64::from(le32(&point[4..]) as i32),
                )
            } else {
                (
                    i64::from(le16(point) as i16),
                    i64::from(le16(&point[2..]) as i16),
                )
            }
        })
        .collect())
}

impl ShapeProperties {
    fn apply(self, anchor: &mut BinaryFloatingAnchor) {
        let get = |id| self.values.get(&id).copied();
        let signed = |id, fallback| get(id).map_or(fallback, |value| i64::from(value as i32));
        anchor.distances = WrapInsets {
            left: signed(0x0384, anchor.distances.left),
            top: signed(0x0385, anchor.distances.top),
            right: signed(0x0386, anchor.distances.right),
            bottom: signed(0x0387, anchor.distances.bottom),
        };
        if let Some(flags) = get(0x03bf) {
            if flags & (1 << 31) != 0 {
                anchor.layout_in_cell = flags & (1 << 15) != 0;
            }
            if flags & (1 << 25) != 0 {
                anchor.allow_overlap = flags & (1 << 9) != 0;
            }
        }
        for (position, horizontal, property) in [
            (&mut anchor.horizontal, true, 0x038f),
            (&mut anchor.vertical, false, 0x0391),
        ] {
            // Word's OfficeArt reference values are zero based.
            if let Some(frame) = get(property + 1).and_then(|reference| {
                reference_frames(horizontal)
                    .get(reference as usize)
                    .copied()
            }) {
                position.relative_from = frame.to_owned();
            }
            let alignments = if horizontal {
                ["left", "center", "right", "inside", "outside"]
            } else {
                ["top", "center", "bottom", "inside", "outside"]
            };
            if let Some(alignment) = get(property)
                .and_then(|align| align.checked_sub(1))
                .and_then(|align| alignments.get(align as usize))
            {
                position.offset = AnchorOffset::Align((*alignment).to_owned());
            }
        }
        let left = signed(0x0140, 0);
        let top = signed(0x0141, 0);
        let width = signed(0x0142, 21600) - left;
        let height = signed(0x0143, 21600) - top;
        if width > 0 && height > 0 {
            anchor.polygon = self
                .polygon
                .into_iter()
                .map(|(x, y)| ((x - left) * 21600 / width, (y - top) * 21600 / height))
                .collect();
        }
    }
}

fn le16(bytes: &[u8]) -> u16 {
    u16::from_le_bytes([bytes[0], bytes[1]])
}

fn le32(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn invalid(message: &str) -> WpsError {
    WpsFormatError::Inconsistent(message.into()).into()
}

fn truncated_art() -> WpsError {
    WpsFormatError::Truncated("OfficeArt drawing properties".into()).into()
}
