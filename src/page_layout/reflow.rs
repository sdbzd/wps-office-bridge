use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroUsize,
};

use crate::float_layout::{
    CollisionFloat, EmuRect, PlacedFloat, WrapInsets, WrapMode, WrapSide,
    resolve_float_collisions_around,
};
use crate::{BinaryAnchorStory, BinaryFloatingAnchor, WpsError};

use super::{
    PageSection, PlannedBlockFlow, PlannedDecoratedFootnoteFlow, PlannedPage, PositionedLine,
    invalid,
};

mod tables;
pub use tables::{
    AnchoredFloatingTable, BinaryTableReflow, FloatingTablePlacement, MeasuredTableReflowPass,
    TableReflowPass, reflow_binary_tables,
};

/// Where the source anchor CP was drawn during this measurement pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct BinaryFloatHost {
    pub section: usize,
    /// Paragraph index for paragraph pagination, or block index for block pagination.
    pub block: usize,
    pub line: usize,
    /// The anchor character's horizontal coordinate for character-relative placement.
    pub character_x: Option<i64>,
}

/// Body pagination and the main-story line selected for each source anchor.
pub struct MeasuredFloatPass {
    pub body: PlannedBlockFlow,
    /// One entry for each source anchor, in the same order. A missing entry
    /// means that the source CP has no visible body line in this pass.
    pub hosts: Vec<Option<BinaryFloatHost>>,
    /// Page-local obstacles already placed by the caller, such as floating
    /// table fragments or fixed header objects, in physical page coordinates.
    pub fixed: Vec<FixedPageFloat>,
}

/// A page-local object whose position is set by an earlier layout step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixedPageFloat {
    pub page: usize,
    pub placed: PlacedFloat,
    pub allow_overlap: bool,
}

impl PlannedDecoratedFootnoteFlow {
    /// Footnote areas as fixed collision obstacles for shape and table reflow.
    /// Pass these through [`MeasuredFloatPass::fixed`]. The body plan already
    /// reserves this space, so these obstacles do not add text wrapping.
    #[must_use]
    pub fn fixed_footnote_areas(&self) -> Vec<FixedPageFloat> {
        let mut rectangles: Vec<_> = self
            .plan
            .footnotes
            .iter()
            .map(|note| (note.page, note.rect))
            .chain(self.decorations.iter().map(|item| (item.page, item.rect)))
            .collect();
        rectangles.sort_unstable_by_key(|&(page, rect)| (page, rect.left, rect.right, rect.top));
        let mut areas: Vec<(usize, EmuRect)> = Vec::new();
        for (page, rect) in rectangles {
            if let Some((previous_page, area)) = areas.last_mut()
                && (*previous_page, area.left, area.right) == (page, rect.left, rect.right)
                && rect.top <= area.bottom
            {
                area.bottom = area.bottom.max(rect.bottom);
            } else {
                areas.push((page, rect));
            }
        }
        areas
            .into_iter()
            .filter_map(|(page, rect)| {
                PlacedFloat::from_geometry(
                    rect,
                    WrapMode::None,
                    WrapSide::Both,
                    WrapInsets::default(),
                    WrapInsets::default(),
                    &[],
                )
                .map(|placed| FixedPageFloat {
                    page,
                    placed,
                    allow_overlap: false,
                })
            })
            .collect()
    }
}

/// Status of one anchor, in source input order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryFloatPlacement {
    /// Indices into [`FloatReflowPass::page_objects`].
    Placed {
        page: usize,
        object: usize,
    },
    MissingHost,
    /// The host was found but its geometry or collision constraints prevented placement.
    Unplaced {
        page: usize,
    },
}

/// One complete pagination and placement pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FloatReflowPass {
    pub body: PlannedBlockFlow,
    /// Placed objects grouped by physical page, ready for line wrapping.
    pub page_objects: Vec<Vec<PlacedFloat>>,
    /// Status of every input anchor, including those without a usable placement.
    pub placements: Vec<BinaryFloatPlacement>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloatReflowStop {
    /// Two consecutive body and object layouts agree.
    Stable,
    /// Remeasurement returned to a previously observed layout.
    Cycle,
    /// The supplied budget was exhausted without observing stability.
    PassLimit,
}

/// The last body-and-object layout, with its termination reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryFloatReflow {
    pub layout: FloatReflowPass,
    pub stop: FloatReflowStop,
    /// Includes the first pass over the supplied initial measurements.
    pub passes: usize,
}

/// Iterate main-story binary WPS pagination and floating shape placement.
///
/// Pass the native section geometries and anchors in the desired collision
/// order. The first pass uses the supplied measurements. On each following
/// pass, the callback can shape lines with `page_objects`, paginate body blocks
/// again and remap each anchor CP to its new line. Page and object coordinates
/// are in EMU. Host paragraph bounds are taken from the host's fragment on its
/// physical page and column.
///
/// A stable result can still contain unplaced anchors if their dimensions,
/// available references or collision constraints prevent placement. On a cycle
/// or budget exhaustion, the layout is a snapshot of the last pass.
///
/// # Errors
/// Returns an error for mismatched input counts, non-main story anchors,
/// invalid page geometry, or an error from the measurement callback.
pub fn reflow_binary_floats(
    sections: &[&PageSection],
    anchors: &[&BinaryFloatingAnchor],
    initial: MeasuredFloatPass,
    max_passes: NonZeroUsize,
    mut remeasure: impl FnMut(&FloatReflowPass) -> Result<MeasuredFloatPass, WpsError>,
) -> Result<BinaryFloatReflow, WpsError> {
    validate_anchors(anchors)?;
    let layout = place_pass(sections, anchors, initial)?;
    let idle = anchors.is_empty() && layout.page_objects.iter().all(Vec::is_empty);
    let (layout, stop, passes) = iterate(layout, idle, max_passes, |pass| {
        place_pass(sections, anchors, remeasure(pass)?)
    })?;
    Ok(BinaryFloatReflow {
        layout,
        stop,
        passes,
    })
}

fn validate_anchors(anchors: &[&BinaryFloatingAnchor]) -> Result<(), WpsError> {
    if anchors
        .iter()
        .any(|anchor| anchor.story != BinaryAnchorStory::Main)
    {
        return Err(invalid("page float reflow requires main-story anchors"));
    }
    Ok(())
}

fn iterate<T: Eq>(
    mut layout: T,
    idle: bool,
    max_passes: NonZeroUsize,
    mut next_pass: impl FnMut(&T) -> Result<T, WpsError>,
) -> Result<(T, FloatReflowStop, usize), WpsError> {
    if idle {
        return Ok((layout, FloatReflowStop::Stable, 1));
    }
    let mut earlier = Vec::new();
    for pass in 2..=max_passes.get() {
        let next = next_pass(&layout)?;
        if layout == next {
            return Ok((next, FloatReflowStop::Stable, pass));
        }
        if earlier.contains(&next) {
            return Ok((next, FloatReflowStop::Cycle, pass));
        }
        earlier.push(std::mem::replace(&mut layout, next));
    }
    Ok((layout, FloatReflowStop::PassLimit, max_passes.get()))
}

type HostKey = (usize, usize, usize);

struct HostIndex<'a> {
    lines: BTreeMap<HostKey, (usize, &'a PositionedLine)>,
    paragraphs: BTreeMap<(usize, usize, usize, usize), EmuRect>,
}

impl<'a> HostIndex<'a> {
    fn new(pages: &'a [PlannedPage], hosts: &[Option<BinaryFloatHost>]) -> Self {
        let wanted_lines: BTreeSet<_> = hosts
            .iter()
            .flatten()
            .map(|host| (host.section, host.block, host.line))
            .collect();
        let wanted_paragraphs: BTreeSet<_> = wanted_lines
            .iter()
            .map(|&(section, block, _)| (section, block))
            .collect();
        let mut index = Self {
            lines: BTreeMap::new(),
            paragraphs: BTreeMap::new(),
        };
        for (page, planned) in pages.iter().enumerate() {
            for line in &planned.lines {
                if !wanted_paragraphs.contains(&(line.section, line.paragraph)) {
                    continue;
                }
                let key = (line.section, line.paragraph, line.line);
                if wanted_lines.contains(&key) {
                    index.lines.insert(key, (page, line));
                }
                index
                    .paragraphs
                    .entry((page, line.column, line.section, line.paragraph))
                    .and_modify(|rect| {
                        rect.top = rect.top.min(line.rect.top);
                        rect.bottom = rect.bottom.max(line.rect.bottom);
                    })
                    .or_insert(line.rect);
            }
        }
        index
    }

    fn locate(&self, host: BinaryFloatHost) -> Option<(usize, &'a PositionedLine, EmuRect)> {
        let &(page, line) = self.lines.get(&(host.section, host.block, host.line))?;
        let paragraph = self.paragraphs[&(page, line.column, line.section, line.paragraph)];
        Some((page, line, paragraph))
    }
}

fn place_pass(
    sections: &[&PageSection],
    anchors: &[&BinaryFloatingAnchor],
    input: MeasuredFloatPass,
) -> Result<FloatReflowPass, WpsError> {
    if input.hosts.len() != anchors.len() {
        return Err(invalid(
            "reflow host count does not match the source anchors",
        ));
    }
    let locations = HostIndex::new(&input.body.pages, &input.hosts);

    let mut by_page = BTreeMap::<_, (Vec<usize>, Vec<CollisionFloat>)>::new();
    let mut placements = vec![BinaryFloatPlacement::MissingHost; anchors.len()];
    for (index, (&anchor, host)) in anchors.iter().zip(input.hosts).enumerate() {
        let Some(host) = host else { continue };
        let Some((page, line, paragraph)) = locations.locate(host) else {
            continue;
        };
        let setup = sections
            .get(host.section)
            .ok_or_else(|| invalid("invalid float host section"))?;
        let planned = &input.body.pages[page];
        placements[index] = BinaryFloatPlacement::Unplaced { page };
        let Some(object) = position(
            anchor,
            host,
            line,
            planned,
            paragraph,
            setup,
            page.is_multiple_of(2),
        )?
        else {
            continue;
        };
        let (indices, objects) = by_page.entry(page).or_default();
        indices.push(index);
        objects.push(object);
    }

    let mut page_objects = vec![Vec::new(); input.body.pages.len()];
    let mut page_obstacles = BTreeMap::<_, Vec<_>>::new();
    for fixed in input.fixed {
        let rect = fixed.placed.object;
        page_objects
            .get_mut(fixed.page)
            .ok_or_else(|| invalid("invalid fixed float page"))?
            .push(fixed.placed);
        page_obstacles
            .entry(fixed.page)
            .or_default()
            .push((rect, fixed.allow_overlap));
    }
    for (page, (indices, objects)) in by_page {
        let obstacles = page_obstacles.remove(&page).unwrap_or_default();
        for (index, placed) in indices
            .into_iter()
            .zip(resolve_float_collisions_around(&objects, obstacles))
        {
            if let Some(placed) = placed {
                let object = page_objects[page].len();
                page_objects[page].push(placed);
                placements[index] = BinaryFloatPlacement::Placed { page, object };
            }
        }
    }
    Ok(FloatReflowPass {
        body: input.body,
        page_objects,
        placements,
    })
}

fn position(
    anchor: &BinaryFloatingAnchor,
    host: BinaryFloatHost,
    line: &PositionedLine,
    page: &PlannedPage,
    paragraph: EmuRect,
    setup: &PageSection,
    odd: bool,
) -> Result<Option<CollisionFloat>, WpsError> {
    if page.width <= 0 || page.height <= 0 {
        return Err(invalid("invalid physical page for float reflow"));
    }
    let page = EmuRect {
        left: 0,
        top: 0,
        right: page.width,
        bottom: page.height,
    };
    let body = setup.body_rectangle(odd)?;
    let horizontal = match anchor.horizontal.relative_from.as_str() {
        "page" => page,
        "margin" => body,
        "column" => line.rect,
        "character" => {
            let Some(x) = host.character_x else {
                return Ok(None);
            };
            EmuRect {
                left: x,
                right: x,
                ..line.rect
            }
        }
        _ => return Ok(None),
    };
    let (vertical, limit) = match anchor.vertical.relative_from.as_str() {
        "page" => (page, page),
        "margin" => (body, body),
        "paragraph" => (paragraph, body),
        "line" => (line.rect, body),
        _ => return Ok(None),
    };
    Ok(anchor
        .place(horizontal, vertical, odd)
        .map(|placed| CollisionFloat {
            placed,
            allow_overlap: anchor.allow_overlap,
            vertical_limit: limit.top..limit.bottom,
        }))
}
