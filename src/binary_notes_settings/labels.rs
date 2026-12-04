//! Match binary footnote and endnote counters with their source sections.

use std::collections::BTreeMap;

use crate::page_layout::PlannedFootnoteFragments;
use crate::{SectionLayout, WpsDocument, WpsError, WpsFormatError};

use super::{BinaryLegacyNoteNumbering, BinaryNoteNumbering, BinaryNoteRestart, invalid, label};

/// The computed marker for an automatically numbered binary note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryNoteLabel {
    /// Global UTF-16 position of the note reference in the main story.
    pub reference_cp: u32,
    /// Zero-based source section containing the reference.
    pub section: usize,
    /// Zero-based physical reference page, when supplied or measured.
    pub page: Option<usize>,
    /// Section whose end receives an endnote, if its placement is known.
    pub endnote_destination_section: Option<usize>,
    /// Number after restart and offset rules have been applied.
    pub number: i64,
    /// Formatted marker, when the stored format is supported.
    pub text: Option<String>,
}

impl WpsDocument {
    /// Number the automatic footnote references in a full-document measured
    /// plan. A continuation reuses the number of its reference page.
    /// Custom reference marks are read from the source text instead.
    ///
    /// # Errors
    /// Returns an error for malformed settings, duplicate or invalid initial
    /// fragments, or an unplaced automatic reference.
    pub fn read_binary_footnote_labels(
        &self,
        plan: &PlannedFootnoteFragments,
    ) -> Result<Vec<BinaryNoteLabel>, WpsError> {
        let notes = self.read_binary_footnotes()?;
        let mut pages = BTreeMap::new();
        for fragment in plan.footnotes.iter().filter(|item| item.bands.start == 0) {
            if fragment.page >= plan.body.pages.len()
                || fragment.bands.is_empty()
                || notes
                    .binary_search_by_key(&fragment.reference_cp, |note| note.reference_cp)
                    .is_err()
                || pages.insert(fragment.reference_cp, fragment.page).is_some()
            {
                return Err(invalid("invalid initial binary footnote fragment"));
            }
        }
        self.number_references(
            notes
                .into_iter()
                .filter(|note| note.automatic)
                .map(|note| (note.reference_cp, pages.get(&note.reference_cp).copied())),
            NoteKind::Footnote,
        )
    }

    /// Number automatic endnotes and identify their destination sections.
    /// Supply a CP-to-physical-page map when legacy endnote numbering restarts
    /// on each page. Custom marks are read from the source text instead.
    ///
    /// # Errors
    /// Returns an error for malformed settings or a missing reference page
    /// when using legacy per-page numbering.
    pub fn read_binary_endnote_labels(
        &self,
        reference_pages: Option<&BTreeMap<u32, usize>>,
    ) -> Result<Vec<BinaryNoteLabel>, WpsError> {
        self.number_references(
            self.read_binary_endnotes()?
                .into_iter()
                .filter(|note| note.automatic)
                .map(|note| {
                    (
                        note.reference_cp,
                        reference_pages
                            .and_then(|pages| pages.get(&note.reference_cp))
                            .copied(),
                    )
                }),
            NoteKind::Endnote,
        )
    }

    fn number_references(
        &self,
        references: impl Iterator<Item = (u32, Option<usize>)>,
        kind: NoteKind,
    ) -> Result<Vec<BinaryNoteLabel>, WpsError> {
        let mut references = references.peekable();
        if references.peek().is_none() {
            return Ok(Vec::new());
        }
        let mut sections = self.layout_sections()?;
        if sections.is_empty() {
            sections.push(SectionLayout {
                cp: 0..self.fib.ccp_text,
                sepx_offset: None,
                modifiers: Vec::new(),
            });
        }
        let legacy = self
            .read_binary_legacy_note_numbering()?
            .map(|settings| match kind {
                NoteKind::Footnote => settings.footnote,
                NoteKind::Endnote => settings.endnote,
            });
        let policies = sections
            .iter()
            .map(|section| {
                if let Some(legacy) = legacy {
                    return Ok(Numbering::Legacy(legacy));
                }
                let settings = section.note_numbering_settings()?;
                let (numbering, default_format) = match kind {
                    NoteKind::Footnote => (settings.footnote, 0),
                    NoteKind::Endnote => (settings.endnote, 2),
                };
                Ok(Numbering::Section(numbering, default_format))
            })
            .collect::<Result<Vec<_>, WpsError>>()?;
        let destinations = match kind {
            NoteKind::Footnote => None,
            NoteKind::Endnote => endnote_destinations(&sections, self.table_block(31)?)?,
        };
        assign_labels(
            references,
            kind,
            &sections,
            &policies,
            destinations.as_deref(),
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NoteKind {
    Footnote,
    Endnote,
}

#[derive(Clone, Copy)]
enum Numbering {
    Section(BinaryNoteNumbering, u16),
    Legacy(BinaryLegacyNoteNumbering),
}

fn assign_labels(
    references: impl Iterator<Item = (u32, Option<usize>)>,
    kind: NoteKind,
    sections: &[SectionLayout],
    policies: &[Numbering],
    destinations: Option<&[usize]>,
) -> Result<Vec<BinaryNoteLabel>, WpsError> {
    let mut previous_section = None;
    let mut section_count = 0i64;
    let mut page_counts = BTreeMap::<usize, i64>::new();

    references
        .enumerate()
        .map(|(index, (reference_cp, page))| {
            if kind == NoteKind::Footnote && page.is_none() {
                return Err(invalid("missing page for automatic binary footnote"));
            }
            let section = sections.partition_point(|section| section.cp.end <= reference_cp);
            if sections
                .get(section)
                .is_none_or(|item| !item.cp.contains(&reference_cp))
            {
                return Err(invalid("binary note reference has no source section"));
            }
            // Count all automatic references in each scope even if the current
            // section displays the number from a different scope.
            if previous_section != Some(section) {
                section_count = 0;
                previous_section = Some(section);
            }
            section_count += 1;
            let page_count = page.map(|page| {
                let count = page_counts.entry(page).or_default();
                *count += 1;
                *count
            });
            let policy = policies[section];
            let restart = match policy {
                Numbering::Section(settings, _) => {
                    settings.restart.unwrap_or(BinaryNoteRestart::Continuous)
                }
                Numbering::Legacy(settings) => settings.restart,
            };
            let ordinal = match restart {
                BinaryNoteRestart::Continuous => i64::try_from(index)
                    .ok()
                    .and_then(|index| index.checked_add(1))
                    .ok_or_else(|| invalid("binary note ordinal overflow"))?,
                BinaryNoteRestart::EachSection => section_count,
                BinaryNoteRestart::EachPage => page_count
                    .ok_or_else(|| invalid("missing reference page for per-page note numbering"))?,
            };
            let (number, format) = match policy {
                Numbering::Section(settings, default) => (
                    settings.display_number(ordinal),
                    Some(settings.format_code.unwrap_or(default)),
                ),
                Numbering::Legacy(settings) => {
                    (settings.display_number(ordinal), settings.format_code)
                }
            };
            let number = number.ok_or_else(|| invalid("binary note number overflow"))?;
            Ok(BinaryNoteLabel {
                reference_cp,
                section,
                page,
                endnote_destination_section: destinations.map(|items| items[section]),
                number,
                text: format.and_then(|code| label(code, number)),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::Sprm;

    fn section(cp: std::ops::Range<u32>, suppress: bool) -> SectionLayout {
        SectionLayout {
            cp,
            sepx_offset: None,
            modifiers: suppress
                .then(|| Sprm {
                    opcode: 0x3012,
                    operand: vec![0],
                })
                .into_iter()
                .collect(),
        }
    }

    #[test]
    fn note_labels_use_source_cp_sections_and_physical_pages() {
        let sections = [
            section(0..20, false),
            section(20..30, false),
            section(30..40, false),
        ];
        let policies = [
            Numbering::Section(
                BinaryNoteNumbering {
                    restart: Some(BinaryNoteRestart::EachPage),
                    ..Default::default()
                },
                0,
            ),
            Numbering::Section(
                BinaryNoteNumbering {
                    restart: Some(BinaryNoteRestart::EachSection),
                    ..Default::default()
                },
                1,
            ),
            Numbering::Section(
                BinaryNoteNumbering {
                    offset_operand: Some(3),
                    format_code: Some(0xffff),
                    ..Default::default()
                },
                0,
            ),
        ];
        let refs = [
            (2, Some(0)),
            (3, Some(0)),
            (10, Some(1)),
            (21, Some(1)),
            (25, Some(2)),
            (31, Some(2)),
        ];
        let labels = assign_labels(
            refs.into_iter(),
            NoteKind::Footnote,
            &sections,
            &policies,
            None,
        )
        .unwrap();
        assert_eq!(
            labels
                .iter()
                .map(|item| (item.section, item.number, item.text.as_deref()))
                .collect::<Vec<_>>(),
            [
                (0, 1, Some("1")),
                (0, 2, Some("2")),
                (0, 1, Some("1")),
                (1, 1, Some("I")),
                (1, 2, Some("II")),
                (2, 8, None)
            ]
        );
        assert!(
            assign_labels(
                [(2, None)].into_iter(),
                NoteKind::Footnote,
                &sections,
                &policies,
                None
            )
            .is_err()
        );
    }

    #[test]
    fn suppressed_endnotes_keep_the_source_numbering_and_move_to_the_next_section_end() {
        let sections = [
            section(0..10, true),
            section(10..20, false),
            section(20..30, true),
        ];
        let policies = [Numbering::Section(
            BinaryNoteNumbering {
                restart: Some(BinaryNoteRestart::EachSection),
                ..Default::default()
            },
            2,
        ); 3];
        let mut dop = [0; 55];
        let destinations = endnote_destinations(&sections, Some(&dop)).unwrap();
        assert_eq!(destinations.as_deref(), Some(&[1, 1, 2][..]));
        let refs = [(2, None), (3, None), (10, None), (20, None)];
        let labels = assign_labels(
            refs.into_iter(),
            NoteKind::Endnote,
            &sections,
            &policies,
            destinations.as_deref(),
        )
        .unwrap();
        assert_eq!(
            labels
                .iter()
                .map(|item| (
                    item.section,
                    item.endnote_destination_section,
                    item.text.as_deref()
                ))
                .collect::<Vec<_>>(),
            [
                (0, Some(1), Some("i")),
                (0, Some(1), Some("ii")),
                (1, Some(1), Some("i")),
                (2, Some(2), Some("i"))
            ]
        );
        dop[54] = 3;
        assert_eq!(
            endnote_destinations(&sections, Some(&dop)).unwrap(),
            Some(vec![2, 2, 2])
        );
        let legacy = [Numbering::Legacy(BinaryLegacyNoteNumbering {
            restart: BinaryNoteRestart::EachPage,
            start_at: 4,
            format_code: Some(2),
        }); 3];
        assert!(
            assign_labels(
                refs.into_iter(),
                NoteKind::Endnote,
                &sections,
                &legacy,
                None
            )
            .is_err()
        );
        let labels = assign_labels(
            [(2, Some(1)), (10, Some(1)), (25, Some(2))].into_iter(),
            NoteKind::Endnote,
            &sections,
            &legacy,
            None,
        )
        .unwrap();
        assert_eq!(
            labels
                .iter()
                .map(|item| item.text.as_deref())
                .collect::<Vec<_>>(),
            [Some("iv"), Some("v"), Some("iv")]
        );
    }
}

fn endnote_destinations(
    sections: &[SectionLayout],
    dop: Option<&[u8]>,
) -> Result<Option<Vec<usize>>, WpsError> {
    let Some(dop) = dop else {
        return Ok(None);
    };
    // DopBase.epc is at the beginning of the word following rncEdn/nEdn.
    let epc = *dop
        .get(54)
        .ok_or_else(|| WpsFormatError::Truncated("DopBase endnote placement".into()))?
        & 3;
    let mut destination = sections.len() - 1;
    let mut destinations = vec![destination; sections.len()];
    match epc {
        0 => {
            for (index, section) in sections.iter().enumerate().rev() {
                // sprmSFEndnote = 0 defers to the next section showing endnotes.
                match section
                    .modifiers
                    .iter()
                    .rev()
                    .find(|item| item.opcode == 0x3012)
                    .map(|item| item.operand.as_slice())
                {
                    None | Some([1]) => destination = index,
                    Some([0]) => {}
                    _ => return Err(invalid("invalid section endnote suppression")),
                }
                destinations[index] = destination;
            }
        }
        3 => {}
        _ => return Err(invalid("invalid document endnote placement")),
    }
    Ok(Some(destinations))
}
