//! Measured footnote allocation shared by the block pagination entry points.

use std::collections::VecDeque;

use crate::float_layout::EmuRect;
use crate::page_layout::{MeasuredFootnoteBands, PositionedFootnoteFragment};
use crate::{WpsError, WpsFormatError};

#[derive(Default)]
pub(crate) struct FootnoteFlow<'a> {
    first_separator: i64,
    continuation_separator: i64,
    reserved: i64,
    fragments: Vec<PositionedFootnoteFragment>,
    pending: VecDeque<PendingFootnote<'a>>,
}

struct PendingFootnote<'a> {
    note: MeasuredFootnoteBands<'a>,
    fragment: usize,
    next_band: usize,
}

impl<'a> FootnoteFlow<'a> {
    pub(crate) fn new(first: i64, continuation: i64) -> Result<Self, WpsError> {
        if first < 0 || continuation < 0 {
            return Err(
                WpsFormatError::Inconsistent("negative footnote separator height".into()).into(),
            );
        }
        Ok(Self {
            first_separator: first,
            continuation_separator: continuation,
            ..Self::default()
        })
    }

    pub(crate) fn reserved(&self) -> i64 {
        self.reserved
    }

    pub(crate) fn first_separator(&self) -> i64 {
        self.first_separator
    }

    pub(crate) fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub(crate) fn new_page(&mut self) {
        self.reserved = 0;
    }

    /// The reference placement has already budgeted for the first band.
    pub(crate) fn reference(
        &mut self,
        note: MeasuredFootnoteBands<'a>,
        page: usize,
        frame: EmuRect,
    ) {
        if self.reserved == 0 {
            self.reserved = self.first_separator;
        }
        let fragment = self.fragments.len();
        let height = note.bands[0];
        self.fragments.push(PositionedFootnoteFragment {
            reference_cp: note.reference_cp,
            page,
            bands: 0..1,
            rect: EmuRect {
                top: frame.bottom - height,
                ..frame
            },
        });
        self.reserved += height;
        if note.bands.len() > 1 {
            self.pending.push_back(PendingFootnote {
                note,
                fragment,
                next_band: 1,
            });
        }
    }

    /// Fill unused body space with pending bands in reference order.
    pub(crate) fn fill(&mut self, page: usize, frame: EmuRect, available: i64) {
        while let Some(pending) = self.pending.front_mut() {
            let separator = if self.reserved == 0 {
                self.continuation_separator
            } else {
                0
            };
            let mut budget = available
                .saturating_sub(self.reserved)
                .saturating_sub(separator);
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
            let fragment = &mut self.fragments[pending.fragment];
            if fragment.page == page {
                fragment.bands.end = end;
                fragment.rect.top -= height;
            } else {
                pending.fragment = self.fragments.len();
                self.fragments.push(PositionedFootnoteFragment {
                    reference_cp: pending.note.reference_cp,
                    page,
                    bands: start..end,
                    rect: EmuRect {
                        top: frame.bottom - height,
                        ..frame
                    },
                });
            }
            pending.next_band = end;
            if end == pending.note.bands.len() {
                self.pending.pop_front();
            }
        }
    }

    pub(crate) fn into_fragments(mut self) -> Vec<PositionedFootnoteFragment> {
        let mut next_bottom = None;
        for note in self.fragments.iter_mut().rev() {
            let bottom = next_bottom
                .filter(|(page, _)| *page == note.page)
                .map_or(note.rect.bottom, |(_, above)| above);
            note.rect.top = bottom - (note.rect.bottom - note.rect.top);
            note.rect.bottom = bottom;
            next_bottom = Some((note.page, note.rect.top));
        }
        self.fragments
    }
}
