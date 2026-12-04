use std::collections::{BTreeMap, BTreeSet};

use super::{
    ArtRecord, BinaryAnchorStory, BinaryFloatingAnchor, DRAWING, DRAWING_GROUP, SHAPE, SHAPE_ID,
    ShapeProperties, WpsDocument, WpsError, art_record, invalid, le16, le32, read_shape_properties,
    truncated_art,
};
use crate::float_layout::{EmuRect, PlacedFloat, WrapInsets, WrapMode};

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

    /// Place a group's wrap contour using authored OfficeArt child polygons
    /// where available. Pass the already resolved root rectangle.
    ///
    /// For tight and through wrapping without an authored group contour,
    /// transformed child contours are projected together as a single object.
    /// A child without a usable polygon contributes its transformed corners.
    ///
    /// # Errors
    /// Returns an error for unreadable drawing data or invalid group geometry.
    pub fn position_binary_group_wrap(
        &self,
        group: &BinaryShapeGroup,
        bounds: EmuRect,
    ) -> Result<PlacedFloat, WpsError> {
        let mut properties = BTreeMap::new();
        if group.uses_child_contours()
            && let Some(bytes) = self.table_block(50)?
        {
            let ids = group.leaf_ids();
            properties = read_member_wrap_properties(bytes, group.anchor.story, &ids)?;
        }
        group.position_wrap_with(bounds, &properties)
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

    /// Place a group's wrap contour from its transformed member rectangles.
    /// An authored group contour takes precedence. Use the document-backed
    /// variant to include authored child polygons.
    ///
    /// # Errors
    /// Returns an error for invalid group geometry.
    pub fn position_wrap(&self, bounds: EmuRect) -> Result<PlacedFloat, WpsError> {
        self.position_wrap_with(bounds, &BTreeMap::new())
    }

    fn uses_child_contours(&self) -> bool {
        matches!(self.anchor.mode, WrapMode::Tight | WrapMode::Through)
            && self.anchor.polygon.len() < 3
    }

    fn leaf_ids(&self) -> BTreeSet<u32> {
        self.shapes
            .iter()
            .filter(|shape| shape.parent.is_some() && shape.group_bounds.is_none())
            .map(|shape| shape.shape_id)
            .collect()
    }

    fn position_wrap_with(
        &self,
        bounds: EmuRect,
        properties: &BTreeMap<u32, ShapeProperties>,
    ) -> Result<PlacedFloat, WpsError> {
        if bounds.left >= bounds.right || bounds.top >= bounds.bottom {
            return Err(invalid("invalid placed group rectangle"));
        }
        if self.uses_child_contours() {
            let contours = self
                .position_members(bounds)?
                .into_iter()
                .zip(&self.shapes)
                .filter(|(_, shape)| shape.parent.is_some() && shape.group_bounds.is_none())
                .map(|(placed, _)| member_contour(&placed, properties.get(&placed.shape_id)))
                .collect::<Result<Vec<_>, _>>()?;
            if contours.iter().any(|contour| !contour.is_empty()) {
                return Ok(PlacedFloat::from_absolute_geometry(
                    bounds,
                    self.anchor.mode,
                    self.anchor.side,
                    WrapInsets::default(),
                    self.anchor.distances,
                    contours,
                ));
            }
        }
        PlacedFloat::from_geometry(
            bounds,
            self.anchor.mode,
            self.anchor.side,
            WrapInsets::default(),
            self.anchor.distances,
            &self.anchor.polygon,
        )
        .ok_or_else(|| invalid("unrepresentable OfficeArt group contour"))
    }
}

fn read_member_wrap_properties(
    mut bytes: &[u8],
    story: BinaryAnchorStory,
    ids: &BTreeSet<u32>,
) -> Result<BTreeMap<u32, ShapeProperties>, WpsError> {
    if art_record(&mut bytes)?.kind != DRAWING_GROUP {
        return Err(invalid("missing OfficeArtDggContainer"));
    }
    let story_label = match story {
        BinaryAnchorStory::Main => 0,
        BinaryAnchorStory::Header => 1,
    };
    let mut properties = BTreeMap::new();
    while let Some((&label, rest)) = bytes.split_first() {
        bytes = rest;
        let drawing = art_record(&mut bytes)?;
        if label != story_label {
            continue;
        }
        if drawing.kind != DRAWING {
            return Err(invalid("missing OfficeArtDgContainer"));
        }
        let mut pending = vec![drawing.bytes];
        while let Some(records) = pending.last_mut() {
            if records.is_empty() {
                pending.pop();
                continue;
            }
            let record = art_record(records)?;
            match record.kind {
                GROUP => pending.push(record.bytes),
                SHAPE => {
                    let mut payload = record.bytes;
                    while !payload.is_empty() {
                        let child = art_record(&mut payload)?;
                        if child.kind == SHAPE_ID {
                            let id = child
                                .bytes
                                .first_chunk::<4>()
                                .copied()
                                .map(u32::from_le_bytes)
                                .ok_or_else(truncated_art)?;
                            if ids.contains(&id) {
                                let mut props = ShapeProperties::default();
                                read_shape_properties(record.bytes, &mut props)?;
                                properties.insert(id, props);
                            }
                            break;
                        }
                    }
                }
                _ => {}
            }
        }
    }
    Ok(properties)
}

fn member_contour(
    member: &PositionedGroupShape,
    props: Option<&ShapeProperties>,
) -> Result<Vec<(i64, i64)>, WpsError> {
    if let Some(points) = props.and_then(|props| authored_contour(member.corners, props)) {
        let rounded = round_contour(&points)?;
        if !rounded.is_empty() {
            return Ok(rounded);
        }
    }
    round_contour(&member.corners)
}

fn authored_contour(corners: [(f64, f64); 4], props: &ShapeProperties) -> Option<Vec<(f64, f64)>> {
    let edge = |id, default| {
        props
            .values
            .get(&id)
            .map_or(default, |&value| f64::from(value as i32))
    };
    let left = edge(0x0140, 0.);
    let top = edge(0x0141, 0.);
    let width = edge(0x0142, 21600.) - left;
    let height = edge(0x0143, 21600.) - top;
    if props.polygon.len() < 3 || width <= 0. || height <= 0. {
        return None;
    }
    let [(x0, y0), (x1, y1), _, (x2, y2)] = corners;
    Some(
        props
            .polygon
            .iter()
            .map(|&(x, y)| {
                let u = (x as f64 - left) / width;
                let v = (y as f64 - top) / height;
                (
                    x0 + u * (x1 - x0) + v * (x2 - x0),
                    y0 + u * (y1 - y0) + v * (y2 - y0),
                )
            })
            .collect(),
    )
}

fn round_contour(points: &[(f64, f64)]) -> Result<Vec<(i64, i64)>, WpsError> {
    let coordinate = |value: f64| {
        let rounded = value.round();
        if (i64::MIN as f64..i64::MAX as f64).contains(&rounded) {
            Ok(rounded as i64)
        } else {
            Err(invalid("unrepresentable OfficeArt member contour"))
        }
    };
    let points = points
        .iter()
        .map(|&(x, y)| Ok((coordinate(x)?, coordinate(y)?)))
        .collect::<Result<Vec<_>, WpsError>>()?;
    let Some(&(x0, y0)) = points.first() else {
        return Ok(Vec::new());
    };
    let Some(&(x1, y1)) = points.iter().find(|&&(x, y)| (x, y) != (x0, y0)) else {
        return Ok(Vec::new());
    };
    let dx = x1 as f64 - x0 as f64;
    let dy = y1 as f64 - y0 as f64;
    Ok(
        if points
            .iter()
            .any(|&(x, y)| dx * (y as f64 - y0 as f64) != dy * (x as f64 - x0 as f64))
        {
            points
        } else {
            Vec::new()
        },
    )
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
                for prop in properties.as_chunks::<6>().0 {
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
    use crate::float_layout::{
        AnchorOffset, AnchorPosition, WrapInsets, WrapMode, WrapSide, wrap_line,
    };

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

    fn polygon_option(points: [(i32, i32); 4]) -> Vec<u8> {
        let mut payload = vec![4, 0, 4, 0, 8, 0];
        for (x, y) in points {
            payload.extend(x.to_le_bytes());
            payload.extend(y.to_le_bytes());
        }
        record(
            0xf00b,
            0x13,
            &[
                0x8383_u16.to_le_bytes().as_slice(),
                &(payload.len() as u32).to_le_bytes(),
                &payload,
            ]
            .concat(),
        )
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
                polygon_option([(0, 0), (10800, 0), (10800, 10800), (0, 10800)]),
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
        let mut group = BinaryShapeGroup {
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
        let frame = EmuRect {
            left: 0,
            top: 0,
            right: 200,
            bottom: 100,
        };
        let placed = group.position_members(frame).unwrap();
        for ((x, y), (expected_x, expected_y)) in
            placed[2]
                .corners
                .into_iter()
                .zip([(88., 60.), (88., 40.), (120., 40.), (120., 60.)])
        {
            assert!((x - expected_x).abs() < 1e-10 && (y - expected_y).abs() < 1e-10);
        }
        assert!(read_bounds(&[0; 15]).is_err());

        group.anchor.mode = WrapMode::Through;
        let data = [
            record(DRAWING_GROUP, 15, &[]),
            vec![0],
            record(DRAWING, 15, &record(GROUP, 15, &bytes)),
        ]
        .concat();
        let properties =
            read_member_wrap_properties(&data, BinaryAnchorStory::Main, &group.leaf_ids()).unwrap();
        let authored = group.position_wrap_with(frame, &properties).unwrap();
        assert_eq!(wrap_line(0..200, 53..54, &[authored]), [0..88, 104..200]);
        let rect = group.position_wrap(frame).unwrap();
        assert_eq!(wrap_line(0..200, 53..54, &[rect]), [0..88, 120..200]);
        group.anchor.polygon = vec![(0, 0), (21600, 0), (21600, 21600), (0, 21600)];
        let root = group.position_wrap_with(frame, &properties).unwrap();
        assert!(wrap_line(0..200, 53..54, &[root]).is_empty());
    }

    #[test]
    fn compound_wrap_unions_overlaps_and_respects_group_mode_and_side() {
        let frame = EmuRect {
            left: 0,
            top: 0,
            right: 100,
            bottom: 10,
        };
        let contour = |left, right| vec![(left, 0), (right, 0), (right, 10), (left, 10)];
        let placed = |mode, side| {
            PlacedFloat::from_absolute_geometry(
                frame,
                mode,
                side,
                WrapInsets::default(),
                WrapInsets::default(),
                vec![contour(10, 20), contour(15, 30), contour(50, 60)],
            )
        };
        assert_eq!(
            wrap_line(0..100, 5..6, &[placed(WrapMode::Through, WrapSide::Both)]),
            [0..10, 30..50, 60..100],
        );
        assert_eq!(
            wrap_line(0..100, 5..6, &[placed(WrapMode::Tight, WrapSide::Both)]),
            [0..10, 60..100],
        );
        let left = wrap_line(0..100, 5..6, &[placed(WrapMode::Through, WrapSide::Left)]);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0], 0..10);
    }
}
