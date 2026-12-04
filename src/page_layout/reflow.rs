use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroUsize,
};

use crate::float_layout::{CollisionFloat, EmuRect, PlacedFloat, resolve_float_collisions_around};
use crate::{BinaryAnchorStory, BinaryFloatingAnchor, WpsError};

use super::{PageSection, PlannedBlockFlow, PlannedPage, PositionedLine, invalid};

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
    if anchors
        .iter()
        .any(|anchor| anchor.story != BinaryAnchorStory::Main)
    {
        return Err(invalid("page float reflow requires main-story anchors"));
    }
    let mut layout = place_pass(sections, anchors, initial)?;
    if anchors.is_empty() && layout.page_objects.iter().all(Vec::is_empty) {
        return Ok(BinaryFloatReflow {
            layout,
            stop: FloatReflowStop::Stable,
            passes: 1,
        });
    }
    let mut earlier = Vec::new();
    for pass in 2..=max_passes.get() {
        let next = place_pass(sections, anchors, remeasure(&layout)?)?;
        if layout == next {
            return Ok(BinaryFloatReflow {
                layout: next,
                stop: FloatReflowStop::Stable,
                passes: pass,
            });
        }
        if earlier.contains(&next) {
            return Ok(BinaryFloatReflow {
                layout: next,
                stop: FloatReflowStop::Cycle,
                passes: pass,
            });
        }
        earlier.push(std::mem::replace(&mut layout, next));
    }
    Ok(BinaryFloatReflow {
        layout,
        stop: FloatReflowStop::PassLimit,
        passes: max_passes.get(),
    })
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
    let mut locations = BTreeMap::new();
    let mut paragraphs = BTreeSet::new();
    for host in input.hosts.iter().flatten() {
        locations.insert((host.section, host.block, host.line), None);
        paragraphs.insert((host.section, host.block));
    }
    let mut paragraph_bounds = BTreeMap::<_, EmuRect>::new();
    for (page, planned) in input.body.pages.iter().enumerate() {
        for line in &planned.lines {
            if !paragraphs.contains(&(line.section, line.paragraph)) {
                continue;
            }
            if let Some(target) = locations.get_mut(&(line.section, line.paragraph, line.line)) {
                *target = Some((page, line));
            }
            paragraph_bounds
                .entry((page, line.column, line.section, line.paragraph))
                .and_modify(|rect| {
                    rect.top = rect.top.min(line.rect.top);
                    rect.bottom = rect.bottom.max(line.rect.bottom);
                })
                .or_insert(line.rect);
        }
    }

    let mut by_page = BTreeMap::<_, (Vec<usize>, Vec<CollisionFloat>)>::new();
    let mut placements = vec![BinaryFloatPlacement::MissingHost; anchors.len()];
    for (index, (&anchor, host)) in anchors.iter().zip(input.hosts).enumerate() {
        let Some(host) = host else { continue };
        let Some((page, line)) = locations
            .get(&(host.section, host.block, host.line))
            .copied()
            .flatten()
        else {
            continue;
        };
        let setup = sections
            .get(host.section)
            .ok_or_else(|| invalid("invalid float host section"))?;
        let planned = &input.body.pages[page];
        let paragraph = paragraph_bounds[&(page, line.column, line.section, line.paragraph)];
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
