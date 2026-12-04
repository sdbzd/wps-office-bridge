use std::{cell::RefCell, collections::BTreeMap};

use crate::{WpsError, page_footnotes::FootnoteFlow};

use super::{
    AnchoredFootnote, FootnoteDecorationHeights, FootnoteLayout, MeasuredBlockSection,
    PlannedDecoratedFootnoteFlow, index_footnotes, paginate_blocks_with_footnote_decorations,
    paginate_flow,
};

/// Paginate page-wide footnotes, retrying when a later column's reference
/// needs space currently occupied by an earlier column. The retry reserves
/// room before laying out the body, preserving explicit breaks and the
/// paragraph and table pagination rules.
///
/// A retry is accepted when it moves at least one reference to an earlier
/// page, keeps all other references from moving later, and uses the proposed
/// footnote space without increasing the total page count. Otherwise the
/// last accepted layout is returned. A zero retry limit uses normal
/// page-bottom footnote placement.
///
/// # Errors
/// Returns an error for invalid measurements, anchors, or page geometry.
pub fn paginate_blocks_with_page_footnote_reflow(
    sections: &[MeasuredBlockSection<'_>],
    notes: &[AnchoredFootnote<'_>],
    decorations: FootnoteDecorationHeights,
    retry_limit: usize,
) -> Result<PlannedDecoratedFootnoteFlow, WpsError> {
    if retry_limit == 0 {
        return paginate_blocks_with_footnote_decorations(sections, notes, decorations);
    }
    let by_block = index_footnotes(sections, notes)?;
    let attempt = |floors: &BTreeMap<usize, i64>| {
        let trial = FootnoteReflowTrial::new(floors);
        let flow = FootnoteFlow::new(decorations, FootnoteLayout::PageBottom)?;
        let plan = paginate_flow(sections, &by_block, flow, Some(&trial), false)?;
        Ok::<_, WpsError>((plan, trial.proposals.into_inner()))
    };
    let mut floors = BTreeMap::new();
    let (mut plan, mut candidates) = attempt(&floors)?;
    let mut references = reference_pages(&plan);
    for _ in 0..retry_limit {
        let Some((page, height)) = candidates.pop_first() else {
            break;
        };
        let previous = floors.insert(page, height);
        if let Ok((candidate, proposals)) = attempt(&floors) {
            let moved = reference_pages(&candidate);
            if candidate.plan.body.pages.len() <= plan.plan.body.pages.len()
                && references_improve(&references, &moved)
                && uses_reserved_space(&candidate, &floors)
            {
                plan = candidate;
                candidates = proposals;
                references = moved;
                continue;
            }
        }
        if let Some(value) = previous {
            floors.insert(page, value);
        } else {
            floors.remove(&page);
        }
    }
    Ok(plan)
}

pub(super) struct FootnoteReflowTrial<'a> {
    floors: &'a BTreeMap<usize, i64>,
    proposals: RefCell<BTreeMap<usize, i64>>,
}

impl<'a> FootnoteReflowTrial<'a> {
    fn new(floors: &'a BTreeMap<usize, i64>) -> Self {
        Self {
            floors,
            proposals: RefCell::default(),
        }
    }

    pub(super) fn floor(&self, page: usize) -> i64 {
        self.floors.get(&page).copied().unwrap_or(0)
    }

    pub(super) fn propose(&self, page: usize, reserve: i128, capacity: i64) {
        if reserve > i128::from(self.floor(page)) && reserve < i128::from(capacity) {
            let reserve = reserve as i64;
            self.proposals
                .borrow_mut()
                .entry(page)
                .and_modify(|existing| *existing = (*existing).min(reserve))
                .or_insert(reserve);
        }
    }
}

fn reference_pages(layout: &PlannedDecoratedFootnoteFlow) -> BTreeMap<u32, usize> {
    layout
        .plan
        .footnotes
        .iter()
        .filter(|note| note.bands.start == 0)
        .map(|note| (note.reference_cp, note.page))
        .collect()
}

fn references_improve(previous: &BTreeMap<u32, usize>, candidate: &BTreeMap<u32, usize>) -> bool {
    if previous.len() != candidate.len() {
        return false;
    }
    let mut improved = false;
    for (reference, page) in previous {
        let Some(new_page) = candidate
            .get(reference)
            .filter(|new_page| *new_page <= page)
        else {
            return false;
        };
        improved |= new_page < page;
    }
    improved
}

fn uses_reserved_space(plan: &PlannedDecoratedFootnoteFlow, floors: &BTreeMap<usize, i64>) -> bool {
    let mut ranges = BTreeMap::<_, (i64, i64)>::new();
    let mut observe = |page, top, bottom| {
        if floors.contains_key(&page) {
            let (start, end) = ranges.entry(page).or_insert((top, bottom));
            *start = (*start).min(top);
            *end = (*end).max(bottom);
        }
    };
    for note in &plan.plan.footnotes {
        observe(note.page, note.rect.top, note.rect.bottom);
    }
    for decoration in &plan.decorations {
        observe(decoration.page, decoration.rect.top, decoration.rect.bottom);
    }
    floors.iter().all(|(page, floor)| {
        ranges
            .get(page)
            .zip(plan.plan.body.pages.get(*page))
            .is_some_and(|(&(top, bottom), page)| {
                bottom.saturating_sub(top) >= *floor
                    && page.lines.iter().all(|line| line.rect.bottom <= top)
            })
    }) && plan.plan.body.table_rows.iter().all(|row| {
        ranges
            .get(&row.page)
            .is_none_or(|&(top, _)| row.rect.bottom <= top)
    })
}
