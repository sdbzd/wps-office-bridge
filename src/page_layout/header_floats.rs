use std::{collections::BTreeSet, ops::Range};

use super::{FixedPageFloat, PageSection, PlannedPage, invalid};
use crate::{
    BinaryAnchorStory, BinaryFloatingAnchor, HeaderFooterSlot, SectionHeaders, WpsDocument,
    WpsError, float_layout::EmuRect,
};

/// An occurrence of a binary header/footer shape on a physical page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryPageHeaderFloat {
    /// Physical page index, starting at zero.
    pub page: usize,
    /// Section whose geometry is used on this page.
    pub section: usize,
    pub slot: HeaderFooterSlot,
    /// Effective story range in the binary document, including inherited stories.
    pub source: Range<u32>,
    pub anchor: BinaryFloatingAnchor,
}

/// Measured story frames for a header/footer shape on a physical page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeaderFloatHost {
    /// Column within the header/footer story. Defaults to the page body width.
    pub column: Option<EmuRect>,
    pub paragraph: Option<EmuRect>,
    pub line: Option<EmuRect>,
    pub character_x: Option<i64>,
}

impl WpsDocument {
    /// Repeat binary header and footer anchors on pages that use their stories.
    ///
    /// Uses the section with which each supplied page starts. The first page
    /// owned by that section selects the first-page stories when configured.
    /// Odd/even story choice follows the effective page number, with inherited
    /// stories sharing the source CP and shape ID of their original slot.
    /// Include every page in physical order so mirrored margins use the
    /// correct sheet parity. The caller can skip rendering occurrences on
    /// automatically inserted blank pages.
    ///
    /// # Errors
    /// Returns an error for invalid story data or an unknown page section.
    pub fn read_binary_page_header_floats(
        &self,
        pages: &[PlannedPage],
    ) -> Result<Vec<BinaryPageHeaderFloat>, WpsError> {
        if pages.is_empty() {
            return Ok(Vec::new());
        }
        let sections = self.section_headers()?;
        let anchors = self.read_binary_floating_anchors()?;
        select_page_floats(&sections, &anchors, pages)
    }
}

impl BinaryPageHeaderFloat {
    /// Place this occurrence using the owning section's geometry and the
    /// measured header/footer story. Use `section` to select the setup, even
    /// for a shape inherited from another section.
    ///
    /// Page- and margin-relative anchors need no measured host. Line-,
    /// paragraph- and character-relative anchors need the matching host frame
    /// or coordinate. The result can enter [`super::MeasuredFloatPass::fixed`].
    ///
    /// # Errors
    /// Returns an error for invalid page geometry.
    pub fn place(
        &self,
        setup: &PageSection,
        host: Option<HeaderFloatHost>,
    ) -> Result<Option<FixedPageFloat>, WpsError> {
        if setup.width <= 0 || setup.height <= 0 {
            return Err(invalid("invalid physical page for header/footer shape"));
        }
        let odd = self.page.is_multiple_of(2);
        let page = EmuRect {
            left: 0,
            top: 0,
            right: setup.width,
            bottom: setup.height,
        };
        let body = setup.body_rectangle(odd)?;
        let host = host.unwrap_or_default();
        let horizontal = match self.anchor.horizontal.relative_from.as_str() {
            "page" => Some(page),
            "margin" => Some(body),
            "column" => Some(host.column.unwrap_or(body)),
            "character" => host.character_x.map(|x| EmuRect {
                left: x,
                right: x,
                ..body
            }),
            _ => None,
        };
        let vertical = match self.anchor.vertical.relative_from.as_str() {
            "page" => Some(page),
            "margin" => Some(body),
            "paragraph" => host.paragraph,
            "line" => host.line,
            _ => None,
        };
        Ok(horizontal
            .zip(vertical)
            .and_then(|(horizontal, vertical)| self.anchor.place(horizontal, vertical, odd))
            .map(|placed| FixedPageFloat {
                page: self.page,
                placed,
                allow_overlap: self.anchor.allow_overlap,
            }))
    }
}

fn select_page_floats(
    sections: &[SectionHeaders<Range<u32>>],
    anchors: &[BinaryFloatingAnchor],
    pages: &[PlannedPage],
) -> Result<Vec<BinaryPageHeaderFloat>, WpsError> {
    let header_anchors: Vec<_> = anchors
        .iter()
        .filter(|anchor| anchor.story == BinaryAnchorStory::Header)
        .collect();
    // Native header anchors are sorted by CP within the story's PLC.
    let mut seen = BTreeSet::new();
    let mut result = Vec::new();
    for (page, planned) in pages.iter().enumerate() {
        let section = sections
            .get(planned.section)
            .ok_or_else(|| invalid("invalid page section for header/footer shape selection"))?;
        let first = seen.insert(planned.section);
        let (header, footer) = section.slots_for_page(first, planned.number % 2 == 0);
        for slot in [header, footer] {
            let Some(source) = section.effective(slot) else {
                continue;
            };
            let start = header_anchors.partition_point(|anchor| anchor.cp < source.start);
            let end = header_anchors.partition_point(|anchor| anchor.cp < source.end);
            result.extend(
                header_anchors[start..end]
                    .iter()
                    .map(|&anchor| BinaryPageHeaderFloat {
                        page,
                        section: planned.section,
                        slot,
                        source: source.clone(),
                        anchor: anchor.clone(),
                    }),
            );
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::{
        float_layout::{AnchorOffset, AnchorPosition, WrapInsets, WrapMode, WrapSide},
        page_layout::{PageColumns, PageMargins, SectionStart},
    };

    fn anchor(cp: u32, story: BinaryAnchorStory) -> BinaryFloatingAnchor {
        BinaryFloatingAnchor {
            cp,
            story,
            shape_id: cp,
            bounds_twips: (0, 0, 2, 3),
            anchor_locked: false,
            horizontal: AnchorPosition {
                relative_from: "margin".into(),
                offset: AnchorOffset::Emu(0),
            },
            vertical: AnchorPosition {
                relative_from: "page".into(),
                offset: AnchorOffset::Emu(100),
            },
            mode: WrapMode::Square,
            side: WrapSide::Both,
            distances: WrapInsets::default(),
            polygon: Vec::new(),
            behind_text: false,
            allow_overlap: false,
            layout_in_cell: false,
            stacking_order: None,
        }
    }

    fn geometry() -> PageSection {
        PageSection {
            xml_range: 0..0,
            start: SectionStart::NextPage,
            width: 30_000,
            height: 40_000,
            margins: PageMargins {
                left: 1_000,
                top: 2_000,
                right: 3_000,
                bottom: 2_000,
                header: 500,
                footer: 500,
                gutter: 0,
            },
            columns: PageColumns::Equal { count: 1, space: 0 },
            mirrored_margins: true,
            gutter_at_top: false,
            right_gutter: false,
            right_to_left: false,
            page_number_start: None,
            page_number_format: None,
            text_direction: None,
        }
    }

    #[test]
    fn header_floats_follow_first_odd_even_and_inherited_stories() {
        use HeaderFooterSlot::{
            DefaultFooter, DefaultHeader, EvenFooter, EvenHeader, FirstFooter, FirstHeader,
        };
        let first = SectionHeaders::new(
            true,
            true,
            [
                Some(100..110),
                Some(110..120),
                Some(120..130),
                Some(130..140),
                Some(140..150),
                Some(150..160),
            ],
            None,
        );
        let mut declared = [None, None, None, None, None, None];
        declared[DefaultFooter.index()] = Some(160..170);
        let second = SectionHeaders::new(true, true, declared, Some(&first));
        let mut anchors = vec![anchor(111, BinaryAnchorStory::Main)];
        anchors.extend(
            (101..=171)
                .step_by(10)
                .map(|cp| anchor(cp, BinaryAnchorStory::Header)),
        );
        let setup = geometry();
        let pages = [(0, 2), (0, 3), (0, 4), (1, 11), (1, 12), (1, 13)].map(|(section, number)| {
            PlannedPage {
                section,
                number,
                width: setup.width,
                height: setup.height,
                lines: Vec::new(),
            }
        });
        let by_page = select_page_floats(&[first, second], &anchors, &pages).unwrap();
        assert_eq!(
            by_page
                .iter()
                .map(|shape| (shape.page, shape.slot, shape.anchor.shape_id))
                .collect::<Vec<_>>(),
            [
                (0, FirstHeader, 141),
                (0, FirstFooter, 151),
                (1, DefaultHeader, 111),
                (1, DefaultFooter, 131),
                (2, EvenHeader, 101),
                (2, EvenFooter, 121),
                (3, FirstHeader, 141),
                (3, FirstFooter, 151),
                (4, EvenHeader, 101),
                (4, EvenFooter, 121),
                (5, DefaultHeader, 111),
                (5, DefaultFooter, 161),
            ]
        );
        assert_eq!(by_page[6].source, 140..150);
        let on_even_sheet = by_page[2].place(&setup, None).unwrap().unwrap();
        assert_eq!(on_even_sheet.page, 1);
        assert_eq!(on_even_sheet.placed.object.left, setup.margins.right);
        assert_eq!(on_even_sheet.placed.object.top, 100);
        assert!(!on_even_sheet.allow_overlap);
    }

    #[test]
    fn header_floats_use_the_measured_host_when_their_anchor_needs_it() {
        let mut anchor = anchor(10, BinaryAnchorStory::Header);
        anchor.horizontal.relative_from = "character".into();
        anchor.vertical.relative_from = "line".into();
        let occurrence = BinaryPageHeaderFloat {
            page: 0,
            section: 0,
            slot: HeaderFooterSlot::DefaultHeader,
            source: 5..15,
            anchor,
        };
        assert!(occurrence.place(&geometry(), None).unwrap().is_none());
        let host = HeaderFloatHost {
            line: Some(EmuRect {
                left: 450,
                top: 600,
                right: 600,
                bottom: 950,
            }),
            character_x: Some(500),
            ..HeaderFloatHost::default()
        };
        let positioned = occurrence.place(&geometry(), Some(host)).unwrap().unwrap();
        assert_eq!(positioned.placed.object.left, 500);
        assert_eq!(positioned.placed.object.top, 700);
        assert_eq!(positioned.placed.object.right, 1_770);
        assert_eq!(positioned.placed.object.bottom, 2_605);
    }
}
