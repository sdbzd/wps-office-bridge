//! Measured footnote allocation shared by the block pagination entry points.

use std::collections::{BTreeMap, VecDeque};

use crate::float_layout::EmuRect;
use crate::page_layout::{
    AnchoredFootnote, FootnoteDecorationHeights, FootnoteDecorationKind, FootnoteLayout,
    PositionedFootnoteDecoration, PositionedFootnoteFragment,
};
use crate::{WpsError, WpsFormatError};

#[derive(Default)]
pub(crate) struct FootnoteFlow<'a> {
    decorations: FootnoteDecorationHeights,
    layout: FootnoteLayout,
    reserved: i64,
    fragments: Vec<(FootnoteArea, PositionedFootnoteFragment)>,
    notices: BTreeMap<FootnoteArea, PositionedFootnoteDecoration>,
    area_bottoms: BTreeMap<FootnoteArea, i64>,
    pending: VecDeque<PendingFootnote<'a>>,
    pending_height: i128,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct FootnoteArea {
    pub(crate) page: usize,
    pub(crate) band: usize,
    pub(crate) column: usize,
}

struct PendingFootnote<'a> {
    note: AnchoredFootnote<'a>,
    fragment: usize,
    next_band: usize,
}

impl<'a> FootnoteFlow<'a> {
    pub(crate) fn new(
        decorations: FootnoteDecorationHeights,
        layout: FootnoteLayout,
    ) -> Result<Self, WpsError> {
        if decorations.separator < 0
            || decorations.continuation_separator < 0
            || decorations.continuation_notice < 0
        {
            return Err(
                WpsFormatError::Inconsistent("negative footnote decoration height".into()).into(),
            );
        }
        Ok(Self {
            decorations,
            layout,
            ..Self::default()
        })
    }

    pub(crate) fn per_column(&self) -> bool {
        self.layout == FootnoteLayout::ColumnBottom
    }

    pub(crate) fn reserved(&self) -> i64 {
        self.reserved
    }

    pub(crate) fn first_separator(&self) -> i64 {
        self.decorations.separator
    }

    // A fit needs either the rest of the note or room to announce continuation.
    pub(crate) fn notice_space(&self, additional_tail: i128) -> i64 {
        self.fresh_notice_space(self.pending_height + additional_tail)
    }

    pub(crate) fn fresh_notice_space(&self, tail: i128) -> i64 {
        tail.min(i128::from(self.decorations.continuation_notice)) as i64
    }

    pub(crate) fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub(crate) fn new_area(&mut self) {
        self.reserved = 0;
    }

    /// The reference placement has already budgeted for the first band.
    pub(crate) fn reference(
        &mut self,
        note: AnchoredFootnote<'a>,
        area: FootnoteArea,
        frame: EmuRect,
    ) {
        if self.reserved == 0 {
            self.reserved = self.decorations.separator;
        }
        let fragment = self.fragments.len();
        let height = note.bands[0];
        self.fragments.push((
            area,
            PositionedFootnoteFragment {
                reference_cp: note.reference_cp,
                page: area.page,
                bands: 0..1,
                rect: EmuRect {
                    top: frame.bottom - height,
                    ..frame
                },
            },
        ));
        self.reserved += height;
        if note.bands.len() > 1 {
            self.pending_height += tail_height(note);
            self.pending.push_back(PendingFootnote {
                note,
                fragment,
                next_band: 1,
            });
        }
    }

    /// Fill unused body space with pending bands in reference order.
    pub(crate) fn fill(&mut self, area: FootnoteArea, frame: EmuRect, available: i64) {
        while let Some(pending) = self.pending.front_mut() {
            let separator = if self.reserved == 0 {
                self.decorations.continuation_separator
            } else {
                0
            };
            let mut budget = available
                .saturating_sub(self.reserved)
                .saturating_sub(separator);
            if self.pending_height > i128::from(budget) {
                budget = budget.saturating_sub(self.decorations.continuation_notice);
            }
            let start = pending.next_band;
            let mut end = start;
            for &height in &pending.note.bands[start..] {
                if height > budget {
                    break;
                }
                budget -= height;
                end += 1;
            }
            if end == start {
                break;
            }
            let height = pending.note.bands[start..end].iter().sum::<i64>();
            self.reserved += separator + height;
            self.pending_height -= i128::from(height);
            let (fragment_area, fragment) = &mut self.fragments[pending.fragment];
            if *fragment_area == area {
                fragment.bands.end = end;
                fragment.rect.top -= height;
            } else {
                pending.fragment = self.fragments.len();
                self.fragments.push((
                    area,
                    PositionedFootnoteFragment {
                        reference_cp: pending.note.reference_cp,
                        page: area.page,
                        bands: start..end,
                        rect: EmuRect {
                            top: frame.bottom - height,
                            ..frame
                        },
                    },
                ));
            }
            pending.next_band = end;
            if end == pending.note.bands.len() {
                self.pending.pop_front();
            }
        }
    }

    pub(crate) fn close_area(&mut self, area: FootnoteArea, frame: EmuRect, text_end: i64) {
        let notice = self.continuation_notice_height();
        let bottom = if self.layout == FootnoteLayout::BeneathText && self.reserved > 0 {
            let bottom = text_end
                .saturating_add(self.reserved)
                .saturating_add(notice)
                .min(frame.bottom);
            self.area_bottoms.insert(area, bottom);
            bottom
        } else {
            frame.bottom
        };
        if notice > 0 && self.reserved > 0 {
            self.notices.insert(
                area,
                PositionedFootnoteDecoration {
                    page: area.page,
                    kind: FootnoteDecorationKind::ContinuationNotice,
                    rect: EmuRect {
                        top: bottom.saturating_sub(notice),
                        bottom,
                        ..frame
                    },
                },
            );
        }
    }

    pub(crate) fn continuation_notice_height(&self) -> i64 {
        if self.has_pending() {
            self.decorations.continuation_notice
        } else {
            0
        }
    }

    pub(crate) fn end_column_band(&mut self, last: FootnoteArea, bottom: i64) {
        for column in 0..=last.column {
            let area = FootnoteArea { column, ..last };
            self.area_bottoms.insert(area, bottom);
            if let Some(notice) = self.notices.get_mut(&area) {
                let height = notice.rect.bottom.saturating_sub(notice.rect.top);
                notice.rect.top = bottom.saturating_sub(height);
                notice.rect.bottom = bottom;
            }
        }
    }

    pub(crate) fn into_positions(
        mut self,
    ) -> (
        Vec<PositionedFootnoteFragment>,
        Vec<PositionedFootnoteDecoration>,
    ) {
        let mut next_bottom = None;
        for (area, note) in self.fragments.iter_mut().rev() {
            let bottom = next_bottom
                .filter(|(previous, _)| previous == area)
                .map_or_else(
                    || {
                        self.notices.get(area).map_or_else(
                            || {
                                self.area_bottoms
                                    .get(area)
                                    .copied()
                                    .unwrap_or(note.rect.bottom)
                            },
                            |notice| notice.rect.top,
                        )
                    },
                    |(_, above)| above,
                );
            note.rect.top = bottom - (note.rect.bottom - note.rect.top);
            note.rect.bottom = bottom;
            next_bottom = Some((*area, note.rect.top));
        }
        let mut decorations: Vec<_> = self.notices.into_iter().collect();
        let mut last_area = None;
        for (area, note) in &self.fragments {
            if last_area == Some(area) {
                continue;
            }
            last_area = Some(area);
            let (height, kind) = if note.bands.start == 0 {
                (
                    self.decorations.separator,
                    FootnoteDecorationKind::Separator,
                )
            } else {
                (
                    self.decorations.continuation_separator,
                    FootnoteDecorationKind::ContinuationSeparator,
                )
            };
            if height > 0 {
                decorations.push((
                    *area,
                    PositionedFootnoteDecoration {
                        page: note.page,
                        kind,
                        rect: EmuRect {
                            top: note.rect.top - height,
                            bottom: note.rect.top,
                            ..note.rect
                        },
                    },
                ));
            }
        }
        decorations.sort_unstable_by_key(|(area, item)| (*area, item.rect.top));
        (
            self.fragments.into_iter().map(|(_, note)| note).collect(),
            decorations
                .into_iter()
                .map(|(_, decoration)| decoration)
                .collect(),
        )
    }
}

pub(crate) fn tail_height(note: AnchoredFootnote<'_>) -> i128 {
    note.bands[1..]
        .iter()
        .map(|&height| i128::from(height))
        .sum()
}
