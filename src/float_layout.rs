//! Writer floating anchors and line-band exclusions.

use std::{collections::BTreeMap, ops::Range};

use roxmltree::{Document, Node};

use crate::format::xml_text;
use crate::word_xml::WORD_NAMESPACES;
use crate::{OoxmlWriter, WpsError, WpsFormatError};

pub(crate) const DRAWING: [&str; 2] = [
    "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing",
    "http://purl.oclc.org/ooxml/drawingml/wordprocessingDrawing",
];

/// A rectangular area in English Metric Units (635 EMU per twip).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmuRect {
    pub left: i64,
    pub top: i64,
    pub right: i64,
    pub bottom: i64,
}

/// A floating object's stored offset or alignment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnchorOffset {
    Emu(i64),
    /// Relative offset in thousandths of one percent.
    Percent(i64),
    Align(String),
}

/// The reference frame and displacement for one position axis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnchorPosition {
    /// The WordprocessingDrawing relativeFrom token, such as margin or line.
    pub relative_from: String,
    pub offset: AnchorOffset,
}

/// The DrawingML text wrapping mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WrapMode {
    None,
    Square,
    Tight,
    Through,
    TopBottom,
}

/// Controls which side of a wrapped object may contain text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WrapSide {
    Both,
    Left,
    Right,
    Largest,
}

/// Per-edge spacing in EMU.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WrapInsets {
    pub left: i64,
    pub top: i64,
    pub right: i64,
    pub bottom: i64,
}

/// An OOXML DrawingML or VML object anchored to a paragraph or run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FloatingAnchor {
    /// Byte range of the anchor in the decoded story XML.
    pub xml_range: Range<usize>,
    /// Owning paragraph in the decoded story XML, if present.
    pub paragraph_range: Option<Range<usize>>,
    pub id: Option<u32>,
    pub name: Option<String>,
    /// Stored width and height in EMU.
    pub extent: (i64, i64),
    pub horizontal: Option<AnchorPosition>,
    pub vertical: Option<AnchorPosition>,
    /// Absolute page offsets used when wp:anchor enables simplePos.
    pub simple_position: Option<(i64, i64)>,
    pub mode: WrapMode,
    pub side: WrapSide,
    pub distances: WrapInsets,
    pub effects: WrapInsets,
    /// Points in the normalized 21600 by 21600 wrapping coordinate system.
    pub polygon: Vec<(i64, i64)>,
    pub behind_text: bool,
    pub allow_overlap: bool,
    pub layout_in_cell: bool,
    pub stacking_order: Option<u32>,
}

/// A floating object whose anchor has been placed in page coordinates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacedFloat {
    pub object: EmuRect,
    /// Text exclusion bounds including effects and text distances.
    pub exclusion: EmuRect,
    pub mode: WrapMode,
    pub side: WrapSide,
    contours: Vec<Vec<(i64, i64)>>,
    distances: WrapInsets,
}

/// An anchored object and its collision constraints for the current page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollisionFloat {
    pub placed: PlacedFloat,
    pub allow_overlap: bool,
    /// The permitted vertical band, in EMU. May be a page, column or cell.
    pub vertical_limit: Range<i64>,
}

/// Lay out already anchored objects on one page in caller-supplied order.
/// An overlapping pair is allowed only when both objects allow it. Later
/// objects move downward while retaining their horizontal anchor. Text
/// exclusion bounds and the wrap contour move with the object.
///
/// The result is aligned with the input. A missing entry needs another frame
/// or has unrepresentable geometry, and does not block subsequent objects.
#[must_use]
pub fn resolve_float_collisions(objects: &[CollisionFloat]) -> Vec<Option<PlacedFloat>> {
    resolve_float_collisions_around(objects, std::iter::empty())
}

pub(crate) fn resolve_float_collisions_around(
    objects: &[CollisionFloat],
    fixed: impl IntoIterator<Item = (EmuRect, bool)>,
) -> Vec<Option<PlacedFloat>> {
    let mut accepted = BTreeMap::<(i64, usize), (EmuRect, bool)>::new();
    for (index, (rect, allows_overlap)) in fixed.into_iter().enumerate() {
        accepted.insert((rect.top, index), (rect, allows_overlap));
    }
    let first_movable = accepted.len();
    objects
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let rect = entry.placed.object;
            let height = rect.bottom.checked_sub(rect.top)?;
            if height <= 0 || rect.left >= rect.right || entry.vertical_limit.is_empty() {
                return None;
            }
            let mut top = rect.top.max(entry.vertical_limit.start);
            let mut bottom = top.checked_add(height)?;
            for &(obstacle, allows) in accepted.values() {
                if obstacle.top >= bottom {
                    break;
                }
                if !(allows && entry.allow_overlap)
                    && obstacle.bottom > top
                    && obstacle.left < rect.right
                    && rect.left < obstacle.right
                {
                    top = obstacle.bottom;
                    bottom = top.checked_add(height)?;
                }
            }
            if bottom > entry.vertical_limit.end {
                return None;
            }
            let placed = entry.placed.translate_down(top.checked_sub(rect.top)?)?;
            accepted.insert(
                (top, first_movable + index),
                (placed.object, entry.allow_overlap),
            );
            Some(placed)
        })
        .collect()
}

impl OoxmlWriter<'_> {
    /// Read DrawingML and VML floating anchors in a document story.
    /// Inline drawings are part of the line's measurements. AlternateContent
    /// contributes the first branch with supported drawing markup.
    ///
    /// # Errors
    /// Returns an error for unreadable story XML or malformed anchor geometry.
    pub fn read_floating_anchors(&self, story: &str) -> Result<Vec<FloatingAnchor>, WpsError> {
        let bytes = self.read_part(story)?;
        let xml = xml_text(&bytes)?;
        let doc = Document::parse(&xml).map_err(|error| invalid(error.to_string()))?;
        let mut anchors = Vec::new();
        for node in doc.descendants().filter(Node::is_element) {
            if drawing_anchor(node) && selected_branch(node) {
                anchors.push(read_anchor(node)?);
            } else if crate::vml_float::candidate(node)
                && selected_branch(node)
                && let Some(anchor) = crate::vml_float::read_anchor(node)
            {
                anchors.push(anchor);
            }
        }
        Ok(anchors)
    }
}

const MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";

fn drawing_anchor(node: Node<'_, '_>) -> bool {
    DRAWING.iter().any(|ns| node.has_tag_name((*ns, "anchor")))
}

pub(crate) fn selected_branch(node: Node<'_, '_>) -> bool {
    node.ancestors()
        .filter(|node| node.has_tag_name((MC, "Choice")) || node.has_tag_name((MC, "Fallback")))
        .all(|branch| {
            let Some(container) = branch
                .parent()
                .filter(|parent| parent.has_tag_name((MC, "AlternateContent")))
            else {
                return true;
            };
            container
                .children()
                .find(|choice| {
                    choice.has_tag_name((MC, "Choice"))
                        && choice.descendants().any(|n| {
                            drawing_anchor(n)
                                || DRAWING.iter().any(|ns| n.has_tag_name((*ns, "inline")))
                                || crate::vml_float::candidate(n)
                        })
                })
                .or_else(|| {
                    container
                        .children()
                        .find(|node| node.has_tag_name((MC, "Fallback")))
                })
                == Some(branch)
        })
}

pub(crate) fn paragraph_range(node: Node<'_, '_>) -> Option<Range<usize>> {
    node.ancestors()
        .find(|n| WORD_NAMESPACES.iter().any(|ns| n.has_tag_name((*ns, "p"))))
        .map(|n| n.range())
}

impl FloatingAnchor {
    /// Place an anchor using the reference rectangles for its respective axes.
    /// For simple positioning, pass the page rectangle on both axes.
    /// The parity flag selects the inside or outside page edge.
    #[must_use]
    pub fn place(
        &self,
        horizontal: EmuRect,
        vertical: EmuRect,
        odd_page: bool,
    ) -> Option<PlacedFloat> {
        let (width, height) = self.extent;
        if width <= 0
            || height <= 0
            || horizontal.left > horizontal.right
            || vertical.top > vertical.bottom
        {
            return None;
        }
        let (left, top) = if let Some((x, y)) = self.simple_position {
            (
                horizontal.left.checked_add(x)?,
                vertical.top.checked_add(y)?,
            )
        } else {
            (
                position(
                    self.horizontal.as_ref(),
                    horizontal.left..horizontal.right,
                    width,
                    odd_page,
                )?,
                position(
                    self.vertical.as_ref(),
                    vertical.top..vertical.bottom,
                    height,
                    odd_page,
                )?,
            )
        };
        let right = left.checked_add(width)?;
        let bottom = top.checked_add(height)?;
        let object = EmuRect {
            left,
            top,
            right,
            bottom,
        };
        PlacedFloat::from_geometry(
            object,
            self.mode,
            self.side,
            self.effects,
            self.distances,
            &self.polygon,
        )
    }
}

/// Return the available horizontal intervals for a line band. Coordinates are
/// EMU, with half-open ranges. The caller can shape text into each interval.
#[must_use]
pub fn wrap_line(
    column: Range<i64>,
    vertical: Range<i64>,
    floats: &[PlacedFloat],
) -> Vec<Range<i64>> {
    if column.is_empty() || vertical.is_empty() {
        return Vec::new();
    }
    let mut blocked = Vec::new();
    for object in floats {
        let mut excluded = object.exclusions(&column, &vertical);
        if let (Some(left), Some(right)) = (
            excluded.iter().map(|range| range.start).min(),
            excluded.iter().map(|range| range.end).max(),
        ) {
            let side = match object.side {
                WrapSide::Largest
                    if left.saturating_sub(column.start) >= column.end.saturating_sub(right) =>
                {
                    WrapSide::Left
                }
                WrapSide::Largest => WrapSide::Right,
                side => side,
            };
            match side {
                WrapSide::Left => {
                    excluded.clear();
                    excluded.push(left..column.end);
                }
                WrapSide::Right => {
                    excluded.clear();
                    excluded.push(column.start..right);
                }
                _ => {}
            }
        }
        blocked.extend(excluded);
    }
    blocked.sort_unstable_by_key(|range| (range.start, range.end));
    let mut available = Vec::new();
    let mut cursor = column.start;
    for range in blocked {
        if cursor < range.start {
            available.push(cursor..range.start);
        }
        cursor = cursor.max(range.end);
    }
    if cursor < column.end {
        available.push(cursor..column.end);
    }
    available
}

impl PlacedFloat {
    fn translate_down(&self, distance: i64) -> Option<Self> {
        let translate = |rect: EmuRect| {
            Some(EmuRect {
                top: rect.top.checked_add(distance)?,
                bottom: rect.bottom.checked_add(distance)?,
                ..rect
            })
        };
        Some(Self {
            object: translate(self.object)?,
            exclusion: translate(self.exclusion)?,
            contours: self
                .contours
                .iter()
                .map(|points| {
                    points
                        .iter()
                        .map(|&(x, y)| Some((x, y.checked_add(distance)?)))
                        .collect::<Option<Vec<_>>>()
                })
                .collect::<Option<Vec<_>>>()?,
            mode: self.mode,
            side: self.side,
            distances: self.distances,
        })
    }

    pub(crate) fn from_geometry(
        object: EmuRect,
        mode: WrapMode,
        side: WrapSide,
        effects: WrapInsets,
        distances: WrapInsets,
        polygon: &[(i64, i64)],
    ) -> Option<Self> {
        let EmuRect {
            left,
            top,
            right,
            bottom,
        } = object;
        let scale = |origin: i64, end: i64, value: i64| {
            i64::try_from(
                i128::from(origin)
                    + (i128::from(end) - i128::from(origin)) * i128::from(value) / 21_600,
            )
            .ok()
        };
        let polygon = polygon
            .iter()
            .map(|&(x, y)| Some((scale(left, right, x)?, scale(top, bottom, y)?)))
            .collect::<Option<Vec<_>>>()?;
        Some(Self::from_absolute_geometry(
            object,
            mode,
            side,
            effects,
            distances,
            vec![polygon],
        ))
    }

    pub(crate) fn from_absolute_geometry(
        object: EmuRect,
        mode: WrapMode,
        side: WrapSide,
        effects: WrapInsets,
        distances: WrapInsets,
        mut contours: Vec<Vec<(i64, i64)>>,
    ) -> Self {
        contours.retain(|points| points.len() >= 3);
        let exclusion = EmuRect {
            left: object
                .left
                .saturating_sub(effects.left)
                .saturating_sub(distances.left),
            right: object
                .right
                .saturating_add(effects.right)
                .saturating_add(distances.right),
            top: object
                .top
                .saturating_sub(effects.top)
                .saturating_sub(distances.top),
            bottom: object
                .bottom
                .saturating_add(effects.bottom)
                .saturating_add(distances.bottom),
        };
        Self {
            object,
            exclusion,
            mode,
            side,
            contours,
            distances,
        }
    }

    fn exclusions(&self, column: &Range<i64>, band: &Range<i64>) -> Vec<Range<i64>> {
        let bounds = self.exclusion;
        if self.mode == WrapMode::None {
            return Vec::new();
        }
        let clip = |r: Range<i64>| r.start.max(column.start)..r.end.min(column.end);
        let mut blocked = if matches!(self.mode, WrapMode::Tight | WrapMode::Through)
            && !self.contours.is_empty()
        {
            let y = band.start.saturating_sub(self.distances.bottom)
                ..band.end.saturating_add(self.distances.top);
            self.contours
                .iter()
                .flat_map(|points| contour_intervals(points, y.clone()))
                .map(|range| {
                    range.start.saturating_sub(self.distances.left)
                        ..range.end.saturating_add(self.distances.right)
                })
                .collect()
        } else if band.end <= bounds.top || band.start >= bounds.bottom {
            Vec::new()
        } else if self.mode == WrapMode::TopBottom {
            vec![column.clone()]
        } else {
            std::iter::once(bounds.left..bounds.right).collect()
        };
        if self.mode == WrapMode::Tight
            && let (Some(first), Some(last)) = (
                blocked.iter().map(|r| r.start).min(),
                blocked.iter().map(|r| r.end).max(),
            )
        {
            blocked.clear();
            blocked.push(first..last);
        }
        blocked
            .into_iter()
            .map(clip)
            .filter(|r| !r.is_empty())
            .collect()
    }
}

// Project a simple polygon into horizontal intervals across the full band.
// Pair the crossing edges within each slab between adjacent vertex heights.
fn contour_intervals(points: &[(i64, i64)], band: Range<i64>) -> Vec<Range<i64>> {
    let mut levels = vec![band.start, band.end];
    levels.extend(
        points
            .iter()
            .filter_map(|&(_, y)| band.contains(&y).then_some(y)),
    );
    levels.sort_unstable();
    levels.dedup();
    let mut intervals = Vec::new();
    for slab in levels.windows(2) {
        let low = slab[0] as f64;
        let high = slab[1] as f64;
        let middle = (low + high) * 0.5;
        let mut edges = Vec::new();
        for (&(x0, y0), &(x1, y1)) in points.iter().zip(points.iter().cycle().skip(1)) {
            if middle < y0.min(y1) as f64 || middle >= y0.max(y1) as f64 {
                continue;
            }
            let x = |y: f64| {
                x0 as f64 + (x1 as f64 - x0 as f64) * (y - y0 as f64) / (y1 as f64 - y0 as f64)
            };
            edges.push((x(middle), x(low), x(high)));
        }
        edges.sort_by(|a, b| a.0.total_cmp(&b.0));
        intervals.extend(edges.as_chunks::<2>().0.iter().map(|pair| {
            let left = pair[0].1.min(pair[0].2).floor() as i64;
            let right = pair[1].1.max(pair[1].2).ceil() as i64;
            left..right
        }));
    }
    intervals
}

pub(crate) fn position(
    axis: Option<&AnchorPosition>,
    frame: Range<i64>,
    extent: i64,
    odd: bool,
) -> Option<i64> {
    match &axis?.offset {
        AnchorOffset::Emu(offset) => frame.start.checked_add(*offset),
        AnchorOffset::Percent(percent) => {
            let width = i128::from(frame.end) - i128::from(frame.start);
            i64::try_from(i128::from(frame.start) + width * i128::from(*percent) / 100_000).ok()
        }
        AnchorOffset::Align(value) => match value.as_str() {
            "left" | "top" => Some(frame.start),
            "right" | "bottom" => frame.end.checked_sub(extent),
            "center" => frame
                .start
                .checked_add(frame.end.checked_sub(frame.start)?.checked_sub(extent)? / 2),
            "inside" | "outside" if (value == "inside") == odd => Some(frame.start),
            "inside" | "outside" => frame.end.checked_sub(extent),
            _ => None,
        },
    }
}

fn read_anchor<'a, 'i>(node: Node<'a, 'i>) -> Result<FloatingAnchor, WpsError> {
    let ns = node.tag_name().namespace().unwrap_or_default();
    let get = |parent: Node<'a, 'i>, tag| parent.children().find(|n| n.has_tag_name((ns, tag)));
    let extent = get(node, "extent").ok_or_else(|| invalid("floating anchor has no extent"))?;
    let extent = (
        required_coordinate(extent, "cx")?,
        required_coordinate(extent, "cy")?,
    );
    let doc = get(node, "docPr");
    let wraps = [
        "wrapNone",
        "wrapSquare",
        "wrapTight",
        "wrapThrough",
        "wrapTopAndBottom",
    ];
    let wrap = node
        .children()
        .find(|n| n.tag_name().namespace() == Some(ns) && wraps.contains(&n.tag_name().name()));
    let mode = match wrap.map(|n| n.tag_name().name()) {
        Some("wrapSquare") => WrapMode::Square,
        Some("wrapTight") => WrapMode::Tight,
        Some("wrapThrough") => WrapMode::Through,
        Some("wrapTopAndBottom") => WrapMode::TopBottom,
        _ => WrapMode::None,
    };
    let side = match wrap.and_then(|n| n.attribute("wrapText")) {
        Some("left") => WrapSide::Left,
        Some("right") => WrapSide::Right,
        Some("largest") => WrapSide::Largest,
        _ => WrapSide::Both,
    };
    let spacing = |name| {
        wrap.and_then(|n| n.attribute(name))
            .or_else(|| node.attribute(name))
            .map(parse_coordinate)
            .transpose()
            .map(|value| value.unwrap_or(0))
    };
    let distances = WrapInsets {
        left: spacing("distL")?,
        top: spacing("distT")?,
        right: spacing("distR")?,
        bottom: spacing("distB")?,
    };
    let effect = wrap
        .and_then(|n| get(n, "effectExtent"))
        .or_else(|| get(node, "effectExtent"));
    let effect_inset = |key| {
        effect
            .and_then(|n| n.attribute(key))
            .map(parse_coordinate)
            .transpose()
            .map(|value| value.unwrap_or(0))
    };
    let effects = WrapInsets {
        left: effect_inset("l")?,
        top: effect_inset("t")?,
        right: effect_inset("r")?,
        bottom: effect_inset("b")?,
    };
    let mut polygon = Vec::new();
    if let Some(points) = wrap.and_then(|n| get(n, "wrapPolygon")) {
        for point in points
            .children()
            .filter(|n| n.has_tag_name((ns, "start")) || n.has_tag_name((ns, "lineTo")))
        {
            polygon.push((
                required_coordinate(point, "x")?,
                required_coordinate(point, "y")?,
            ));
        }
    }
    let simple_position = if enabled(node.attribute("simplePos")) {
        let absolute =
            get(node, "simplePos").ok_or_else(|| invalid("missing simple anchor position"))?;
        Some((
            required_coordinate(absolute, "x")?,
            required_coordinate(absolute, "y")?,
        ))
    } else {
        None
    };
    let axis = |name| -> Result<Option<AnchorPosition>, WpsError> {
        let Some(group) = get(node, name) else {
            return Ok(None);
        };
        let relative_from = group
            .attribute("relativeFrom")
            .ok_or_else(|| invalid("missing anchor reference frame"))?;
        let offset = if let Some(offset) = get(group, "posOffset").and_then(|n| n.text()) {
            AnchorOffset::Emu(parse_coordinate(offset)?)
        } else if let Some(alignment) = get(group, "align").and_then(|n| n.text()) {
            AnchorOffset::Align(alignment.trim().to_owned())
        } else {
            // Office extensions can store a percentage offset. Keep the
            // original source available and leave this axis unresolved.
            return Ok(None);
        };
        Ok(Some(AnchorPosition {
            relative_from: relative_from.to_owned(),
            offset,
        }))
    };
    Ok(FloatingAnchor {
        xml_range: node.range(),
        paragraph_range: paragraph_range(node),
        id: doc
            .and_then(|n| n.attribute("id"))
            .and_then(|raw| raw.parse().ok()),
        name: doc.and_then(|n| n.attribute("name")).map(str::to_owned),
        extent,
        horizontal: axis("positionH")?,
        vertical: axis("positionV")?,
        simple_position,
        mode,
        side,
        distances,
        effects,
        polygon,
        behind_text: enabled(node.attribute("behindDoc")),
        allow_overlap: enabled(node.attribute("allowOverlap")),
        layout_in_cell: enabled(node.attribute("layoutInCell")),
        stacking_order: node
            .attribute("relativeHeight")
            .and_then(|raw| raw.parse().ok()),
    })
}

fn required_coordinate(node: Node<'_, '_>, key: &str) -> Result<i64, WpsError> {
    parse_coordinate(
        node.attribute(key)
            .ok_or_else(|| invalid(format!("missing anchor coordinate {key}")))?,
    )
}

fn parse_coordinate(raw: &str) -> Result<i64, WpsError> {
    raw.trim()
        .parse()
        .map_err(|_| invalid(format!("invalid anchor coordinate {raw}")))
}

fn enabled(value: Option<&str>) -> bool {
    matches!(value, Some("1" | "true" | "on"))
}

fn invalid(message: impl Into<String>) -> WpsError {
    WpsFormatError::Inconsistent(message.into()).into()
}
