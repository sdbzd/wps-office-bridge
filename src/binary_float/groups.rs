use std::collections::BTreeMap;

use super::{
    ArtRecord, BinaryAnchorStory, BinaryFloatingAnchor, DRAWING, DRAWING_GROUP, SHAPE, SHAPE_ID,
    WpsDocument, WpsError, art_record, invalid, le16, le32, truncated_art,
};
use crate::float_layout::EmuRect;

const GROUP: u16 = 0xf003;
const GROUP_BOUNDS: u16 = 0xf009;
const CHILD_ANCHOR: u16 = 0xf00f;

/// Rectangle in the coordinate system stored by an OfficeArt group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OfficeArtBounds {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// One group or child shape in OfficeArt drawing order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryGroupShape {
    pub shape_id: u32,
    /// Index into the same shape list. Only the root has no parent.
    pub parent: Option<usize>,
    /// Child rectangle relative to the parent group's coordinate space.
    pub child_bounds: Option<OfficeArtBounds>,
    /// The rectangle that defines this group's local coordinate space.
    pub group_bounds: Option<OfficeArtBounds>,
    /// Signed clockwise rotation in units of 1/65536 degree.
    pub rotation: i32,
    pub flip_horizontal: bool,
    pub flip_vertical: bool,
}

/// A binary floating group anchored to a Writer story.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryShapeGroup {
    pub anchor: BinaryFloatingAnchor,
    /// Parent-first drawing order, with the anchored group at index zero.
    pub shapes: Vec<BinaryGroupShape>,
}

/// A group member mapped to page coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct PositionedGroupShape {
    pub shape_id: u32,
    pub parent: Option<usize>,
    /// Original top-left, top-right, bottom-right and bottom-left corners in EMU.
    pub corners: [(f64, f64); 4],
}

impl WpsDocument {
    /// Read floating OfficeArt groups tied to binary main or header story anchors.
    /// Each group's shapes retain their nesting and source coordinates.
    ///
    /// # Errors
    /// Returns an error for malformed anchors or truncated group drawing records.
    pub fn read_binary_shape_groups(&self) -> Result<Vec<BinaryShapeGroup>, WpsError> {
        let Some(art) = self.table_block(50)? else {
            return Ok(Vec::new());
        };
        parse_groups(art, self.read_binary_floating_anchors()?)
    }
}

impl BinaryShapeGroup {
    /// Map group and child rectangles onto a placed root anchor's object
    /// rectangle. Use the object bounds returned by [`BinaryFloatingAnchor::place`]
    /// or by collision resolution. Returns corners in the order in `shapes`.
    ///
    /// # Errors
    /// Returns an error for missing parent frames or degenerate group coordinates.
    pub fn position_members(&self, bounds: EmuRect) -> Result<Vec<PositionedGroupShape>, WpsError> {
        if bounds.left >= bounds.right || bounds.top >= bounds.bottom {
            return Err(invalid("invalid placed group rectangle"));
        }
        let mut transforms: Vec<Option<Affine>> = Vec::with_capacity(self.shapes.len());
        let mut positioned = Vec::with_capacity(self.shapes.len());
        for (index, shape) in self.shapes.iter().enumerate() {
            let (parent, bounds) = match shape.parent {
                Some(parent) => (
                    transforms
                        .get(parent)
                        .copied()
                        .flatten()
                        .ok_or_else(|| invalid("missing parent group transform"))?,
                    rect(
                        shape
                            .child_bounds
                            .ok_or_else(|| invalid("missing OfficeArt child anchor"))?,
                    ),
                ),
                None if index == 0 => (
                    Affine::IDENTITY,
                    [
                        bounds.left as f64,
                        bounds.top as f64,
                        bounds.right as f64,
                        bounds.bottom as f64,
                    ],
                ),
                None => return Err(invalid("missing OfficeArt group parent")),
            };
            let [left, top, right, bottom] = bounds;
            if left > right || top > bottom {
                return Err(invalid("inverted OfficeArt child anchor"));
            }
            let transform = parent.compose(Affine::orientation(bounds, shape));
            transforms.push(
                shape
                    .group_bounds
                    .map(|coordinates| {
                        Affine::scale_into(rect(coordinates), bounds)
                            .map(|scale| transform.compose(scale))
                    })
                    .transpose()?,
            );
            let corners = [(left, top), (right, top), (right, bottom), (left, bottom)]
                .map(|(x, y)| transform.point(x, y));
            if corners
                .iter()
                .any(|&(x, y)| !x.is_finite() || !y.is_finite())
            {
                return Err(invalid("unrepresentable OfficeArt group transform"));
            }
            positioned.push(PositionedGroupShape {
                shape_id: shape.shape_id,
                parent: shape.parent,
                corners,
            });
        }
        Ok(positioned)
    }
}

fn parse_groups(
    mut bytes: &[u8],
    anchors: Vec<BinaryFloatingAnchor>,
) -> Result<Vec<BinaryShapeGroup>, WpsError> {
    if anchors.is_empty() {
        return Ok(Vec::new());
    }
    if art_record(&mut bytes)?.kind != DRAWING_GROUP {
        return Err(invalid("missing OfficeArtDggContainer"));
    }
    let mut anchors: BTreeMap<_, _> = anchors
        .into_iter()
        .map(|anchor| ((anchor.story, anchor.shape_id), anchor))
        .collect();
    let mut groups = Vec::new();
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
        while let Some(current) = pending.last_mut() {
            if current.is_empty() {
                pending.pop();
                continue;
            }
            let record = art_record(current)?;
            if record.kind != GROUP {
                continue;
            }
            let mut children = record.bytes;
            let root = group_header(&mut children, None)?;
            if let Some(anchor) = anchors.remove(&(story, root.shape_id)) {
                let shapes = read_members(root, children)?;
                groups.push(BinaryShapeGroup { anchor, shapes });
            } else {
                pending.push(children);
            }
        }
    }
    Ok(groups)
}

fn read_members(
    root: BinaryGroupShape,
    children: &[u8],
) -> Result<Vec<BinaryGroupShape>, WpsError> {
    let mut shapes = vec![root];
    let mut pending = vec![(0, children)];
    while let Some((parent, current)) = pending.last_mut() {
        if current.is_empty() {
            pending.pop();
            continue;
        }
        let record = art_record(current)?;
        let parent = Some(*parent);
        match record.kind {
            GROUP => {
                let mut children = record.bytes;
                let root = group_header(&mut children, parent)?;
                pending.push((shapes.len(), children));
                shapes.push(root);
            }
            SHAPE => {
                if let Some(shape) = read_shape(record, parent)? {
                    shapes.push(shape);
                }
            }
            _ => {}
        }
    }
    Ok(shapes)
}

fn group_header(bytes: &mut &[u8], parent: Option<usize>) -> Result<BinaryGroupShape, WpsError> {
    let shape = art_record(bytes)?;
    if shape.kind != SHAPE {
        return Err(invalid("missing OfficeArt group shape"));
    }
    read_shape(shape, parent)?
        .filter(|shape| shape.group_bounds.is_some())
        .ok_or_else(|| invalid("missing OfficeArt group coordinates"))
}

fn read_shape(
    record: ArtRecord<'_>,
    parent: Option<usize>,
) -> Result<Option<BinaryGroupShape>, WpsError> {
    let mut records = record.bytes;
    let mut identity = None;
    let mut group_bounds = None;
    let mut child_bounds = None;
    let mut rotation = 0;
    while !records.is_empty() {
        let child = art_record(&mut records)?;
        match child.kind {
            SHAPE_ID => {
                let id = child.bytes.get(..8).ok_or_else(truncated_art)?;
                identity = Some((le32(id), le32(&id[4..])));
            }
            GROUP_BOUNDS => group_bounds = Some(read_bounds(child.bytes)?),
            CHILD_ANCHOR => child_bounds = Some(read_bounds(child.bytes)?),
            0xf00b | 0xf121 | 0xf122 => {
                let count = usize::from(child.version_instance >> 4);
                let properties = child.bytes.get(..count * 6).ok_or_else(truncated_art)?;
                for prop in properties.chunks_exact(6) {
                    if le16(prop) == 4 {
                        rotation = le32(&prop[2..]) as i32;
                    }
                }
            }
            _ => {}
        }
    }
    let (shape_id, flags) = identity.ok_or_else(|| invalid("missing OfficeArt shape ID"))?;
    if flags & 8 != 0 {
        return Ok(None);
    }
    Ok(Some(BinaryGroupShape {
        shape_id,
        parent,
        child_bounds,
        group_bounds,
        rotation,
        flip_horizontal: flags & 0x40 != 0,
        flip_vertical: flags & 0x80 != 0,
    }))
}

fn read_bounds(bytes: &[u8]) -> Result<OfficeArtBounds, WpsError> {
    let raw = bytes.get(..16).ok_or_else(truncated_art)?;
    let [left, top, right, bottom] = [0, 4, 8, 12].map(|offset| le32(&raw[offset..]) as i32);
    Ok(OfficeArtBounds {
        left,
        top,
        right,
        bottom,
    })
}

fn rect(bounds: OfficeArtBounds) -> [f64; 4] {
    [bounds.left, bounds.top, bounds.right, bounds.bottom].map(f64::from)
}

#[derive(Clone, Copy)]
struct Affine {
    x: [f64; 3],
    y: [f64; 3],
}

impl Affine {
    const IDENTITY: Self = Self {
        x: [1., 0., 0.],
        y: [0., 1., 0.],
    };

    fn point(self, x: f64, y: f64) -> (f64, f64) {
        (
            self.x[0] * x + self.x[1] * y + self.x[2],
            self.y[0] * x + self.y[1] * y + self.y[2],
        )
    }

    fn compose(self, inner: Self) -> Self {
        let row = |[x, y, t]: [f64; 3]| {
            [
                x * inner.x[0] + y * inner.y[0],
                x * inner.x[1] + y * inner.y[1],
                x * inner.x[2] + y * inner.y[2] + t,
            ]
        };
        Self {
            x: row(self.x),
            y: row(self.y),
        }
    }

    fn scale_into(source: [f64; 4], dest: [f64; 4]) -> Result<Self, WpsError> {
        let [left, top, right, bottom] = source;
        if left >= right || top >= bottom {
            return Err(invalid("degenerate OfficeArt group coordinates"));
        }
        let sx = (dest[2] - dest[0]) / (right - left);
        let sy = (dest[3] - dest[1]) / (bottom - top);
        Ok(Self {
            x: [sx, 0., dest[0] - sx * left],
            y: [0., sy, dest[1] - sy * top],
        })
    }

    fn orientation([left, top, right, bottom]: [f64; 4], shape: &BinaryGroupShape) -> Self {
        let (sin, cos) = (f64::from(shape.rotation) / 65536.).to_radians().sin_cos();
        let sx = if shape.flip_horizontal { -1. } else { 1. };
        let sy = if shape.flip_vertical { -1. } else { 1. };
        let (cx, cy) = (left.midpoint(right), top.midpoint(bottom));
        let (a, b, c, d) = (cos * sx, -sin * sy, sin * sx, cos * sy);
        Self {
            x: [a, b, cx - a * cx - b * cy],
            y: [c, d, cy - c * cx - d * cy],
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::float_layout::{AnchorOffset, AnchorPosition, WrapInsets, WrapMode, WrapSide};

    fn record(kind: u16, version: u16, payload: &[u8]) -> Vec<u8> {
        [
            version.to_le_bytes().as_slice(),
            &kind.to_le_bytes(),
            &(payload.len() as u32).to_le_bytes(),
            payload,
        ]
        .concat()
    }

    fn bounds(kind: u16, edges: [i32; 4]) -> Vec<u8> {
        record(kind, 0, &edges.map(i32::to_le_bytes).concat())
    }

    #[test]
    fn group_members_compose_clockwise_rotation_flip_and_nonsquare_scale() {
        let root = record(
            SHAPE,
            15,
            &[
                bounds(GROUP_BOUNDS, [0, 0, 100, 100]),
                record(
                    SHAPE_ID,
                    2,
                    &[2050u32.to_le_bytes(), 1u32.to_le_bytes()].concat(),
                ),
            ]
            .concat(),
        );
        let child_group = record(
            SHAPE,
            15,
            &[
                bounds(GROUP_BOUNDS, [0, 0, 10, 10]),
                record(
                    SHAPE_ID,
                    2,
                    &[2051u32.to_le_bytes(), 0x43u32.to_le_bytes()].concat(),
                ),
                record(
                    0xf00b,
                    0x13,
                    &[
                        4u16.to_le_bytes().as_slice(),
                        &(90i32 * 65536).to_le_bytes(),
                    ]
                    .concat(),
                ),
                bounds(CHILD_ANCHOR, [20, 20, 60, 60]),
            ]
            .concat(),
        );
        let child = record(
            SHAPE,
            15,
            &[
                record(
                    SHAPE_ID,
                    2,
                    &[2052u32.to_le_bytes(), 0x82u32.to_le_bytes()].concat(),
                ),
                bounds(CHILD_ANCHOR, [0, 0, 5, 4]),
            ]
            .concat(),
        );
        let bytes = [root, record(GROUP, 15, &[child_group, child].concat())].concat();
        let mut slice = bytes.as_slice();
        let root = group_header(&mut slice, None).unwrap();
        let shapes = read_members(root, slice).unwrap();
        assert_eq!(shapes[2].parent, Some(1));
        let axis = AnchorPosition {
            relative_from: "page".into(),
            offset: AnchorOffset::Emu(0),
        };
        let group = BinaryShapeGroup {
            anchor: BinaryFloatingAnchor {
                cp: 0,
                story: BinaryAnchorStory::Main,
                shape_id: 2050,
                bounds_twips: (0, 0, 1, 1),
                anchor_locked: false,
                horizontal: axis.clone(),
                vertical: axis,
                mode: WrapMode::Square,
                side: WrapSide::Both,
                distances: WrapInsets::default(),
                polygon: Vec::new(),
                behind_text: false,
                allow_overlap: false,
                layout_in_cell: false,
                stacking_order: None,
            },
            shapes,
        };
        let placed = group
            .position_members(EmuRect {
                left: 0,
                top: 0,
                right: 200,
                bottom: 100,
            })
            .unwrap();
        for ((x, y), (expected_x, expected_y)) in
            placed[2]
                .corners
                .into_iter()
                .zip([(88., 60.), (88., 40.), (120., 40.), (120., 60.)])
        {
            assert!((x - expected_x).abs() < 1e-10 && (y - expected_y).abs() < 1e-10);
        }
        assert!(read_bounds(&[0; 15]).is_err());
    }
}
