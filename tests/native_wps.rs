//! Opt-in tests of genuine Kingsoft WPS Writer files from public sources.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{env, fs, path::Path};
use wpsio::{CellMargins, PreferredWidth, RowHeight, WriterSource};

#[test]
#[ignore = "requires the native WPS files in tests/native_wps_samples.tsv"]
fn public_native_wps_layout_and_round_trip() {
    let dir = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    let mut field_count = 0;
    let mut files_with_modern_borders = 0;
    for line in include_str!("native_wps_samples.tsv").lines() {
        let (name, _) = line.split_once('\t').unwrap();
        let bytes =
            fs::read(Path::new(&dir).join(name)).unwrap_or_else(|error| panic!("{name}: {error}"));
        let source =
            WriterSource::from_bytes(&bytes).unwrap_or_else(|error| panic!("{name}: {error}"));
        let WriterSource::Binary(mut source) = source else {
            panic!("{name}: expected a native binary WPS file");
        };
        assert!(
            source.document().container.get("WpsCustomData").is_some(),
            "{name}"
        );
        assert_eq!(source.to_bytes().unwrap().as_ref(), bytes, "{name}");

        let doc = source.document();
        let units: Vec<_> = doc.text.encode_utf16().collect();
        let fields = wpsio::fld::extract_fields(&doc.text);
        for field in &fields {
            assert_eq!(
                units.get(field.cp),
                Some(&(wpsio::fld::FIELD_BEGIN as u16)),
                "{name}: field CP {} must point at the opening marker",
                field.cp
            );
        }
        assert!(fields.windows(2).all(|pair| pair[0].cp < pair[1].cp), "{name}");
        field_count += fields.len();
        let bookmarks = doc
            .read_binary_bookmarks()
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(
            bookmarks
                .iter()
                .all(|bookmark| bookmark.cp_start <= bookmark.cp_end)
        );
        let tables = doc.table_structure().unwrap();
        let sections = doc.read_binary_page_sections().unwrap();
        let headers = doc.section_headers().unwrap();
        let breaks = doc.read_binary_flow_breaks().unwrap();
        let anchors = doc.read_binary_floating_anchors().unwrap();
        let groups = doc
            .read_binary_shape_groups()
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(groups.iter().all(|group| anchors.contains(&group.anchor)));
        let notes = doc.read_binary_footnotes().unwrap();
        doc.read_binary_footnote_stories().unwrap();
        let endnotes = doc.read_binary_endnotes().unwrap();
        doc.read_binary_endnote_stories().unwrap();
        assert!(
            endnotes
                .iter()
                .all(|note| note.reference_cp < doc.fib.ccp_text)
        );
        doc.read_binary_kinsoku().unwrap();
        assert!(
            notes
                .iter()
                .all(|note| note.reference_cp < doc.fib.ccp_text)
        );
        assert_eq!(sections.len(), headers.len(), "{name}");
        doc.formatting()
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let mut has_modern_borders = false;
        for row in tables.iter().flat_map(|table| &table.rows) {
            assert_eq!(row.geometry().cells.len(), row.cells.len(), "{name}");
            let stored = row.properties.direct_modern_borders()
                .unwrap_or_else(|error| panic!("{name}: row border: {error}"));
            has_modern_borders |= stored.is_some();
            for index in 0..row.cells.len() {
                row.direct_modern_cell_border_overrides(index)
                    .unwrap_or_else(|error| panic!("{name}: cell border: {error}"));
            }
        }
        files_with_modern_borders += usize::from(has_modern_borders);

        match name {
            "wuhan-publisher-float.wps" => assert!(has_modern_borders),
            "hbut-01.wps" => {
                assert_eq!(tables.len(), 6);
                assert_eq!(breaks.len(), 6);
                let row = &tables[0].rows[0];
                assert_eq!(row.cells[0].row_span, 11);
                check_vertical_merge_pagination(&tables[0], &sections[0].setup);
                assert_eq!(row.properties.cannot_split, Some(true));
                let geometry = row.geometry();
                assert_eq!(geometry.height, RowHeight::AtLeast(312));
                assert_eq!(
                    geometry.preferred_table_width,
                    Some(PreferredWidth::Twips(8973))
                );
                assert_eq!(
                    geometry.cells[0].preferred_width,
                    Some(PreferredWidth::Twips(531))
                );
                assert_eq!(
                    geometry.cells[0].margins,
                    CellMargins {
                        top: 57,
                        left: 57,
                        bottom: 57,
                        right: 57,
                    }
                );
            }
            "yantai-01.wps" => {
                assert_eq!(anchors.len(), 1);
                assert_eq!(tables[0].rows.len(), 20);
                let margins = tables[0].rows[0].geometry().cells[0].margins;
                assert_eq!(
                    (margins.top, margins.left, margins.bottom, margins.right),
                    (0, 108, 0, 108)
                );
                check_measured_pagination(&tables[0], &sections[0].setup);
            }
            "yantai-04.wps" => {
                let row = &tables[0].rows[0];
                assert!(row.properties.floating_position().is_some());
                assert_eq!(row.geometry().height, RowHeight::Exact(599));
                check_floating_table_pagination(&tables[0], &sections[0].setup);
                let cp = row.cp.end - 1;
                let original_streams = doc.container.clone();
                source
                    .replace_table_row_operand(cp, 0x9407, &(-600_i16).to_le_bytes())
                    .unwrap();
                let output = source.to_bytes().unwrap();
                assert_eq!(output.len(), bytes.len());
                assert_eq!(
                    output
                        .iter()
                        .zip(&bytes)
                        .filter(|(new, old)| new != old)
                        .count(),
                    1
                );
                let WriterSource::Binary(reopened) = WriterSource::from_bytes(&output).unwrap()
                else {
                    panic!("edited file changed format");
                };
                let actual = reopened.document().table_structure().unwrap();
                assert_eq!(actual[0].rows[0].geometry().height, RowHeight::Exact(600));
                assert_eq!(actual[0].rows[0].geometry().cells, row.geometry().cells);
                assert_eq!(
                    actual[0].rows[0].properties.floating_position(),
                    row.properties.floating_position()
                );
                let updated_streams = &reopened.document().container;
                for stream in &original_streams.streams {
                    if stream.name == "Data" {
                        assert_ne!(updated_streams.get(&stream.name), Some(stream));
                    } else {
                        assert_eq!(updated_streams.get(&stream.name), Some(stream));
                    }
                }
            }
            "yuexiu-06.wps" => {
                assert_eq!(sections.len(), 2);
                assert_eq!(anchors.len(), 2);
            }
            "ujs-paper.wps" => {
                assert_eq!(bookmarks.len(), 7);
                assert_eq!(
                    (
                        &*bookmarks[0].name,
                        bookmarks[0].cp_start,
                        bookmarks[0].cp_end
                    ),
                    ("_ftn1", 9475, 9641)
                );
                assert_eq!(sections.len(), 4);
                assert_eq!(tables.len(), 3);
                assert_eq!(breaks.len(), 1);
                assert_eq!(anchors.len(), 3);
                check_continuous_columns(&mut source, &sections[2].setup, &sections[3].setup);
                check_multicolumn_footnotes(&sections[2].setup);
                check_native_binding_mode(&bytes);
            }
            "zhuhai-03.wps" => {
                let [group] = groups.as_slice() else {
                    panic!("expected one floating OfficeArt group");
                };
                assert_eq!(group.anchor.shape_id, 2050);
                assert_eq!(group.shapes.len(), 17);
                assert_eq!(
                    (
                        group.shapes[3].shape_id,
                        group.shapes[3].parent,
                        group.shapes[4].parent
                    ),
                    (2053, Some(0), Some(3))
                );
                let subdivision = group.shapes[3].group_bounds.unwrap();
                assert_eq!((subdivision.left, subdivision.top), (18328, 158647));
                let origin = sections[0].setup.column_rectangles(true).unwrap()[0];
                let placed = group.anchor.place(origin, origin, true).unwrap();
                let members = group.position_members(placed.object).unwrap();
                assert_eq!(members.len(), group.shapes.len());
                let mut through = group.clone();
                through.anchor.mode = wpsio::float_layout::WrapMode::Through;
                through.anchor.polygon.clear();
                let wrap = doc
                    .position_binary_group_wrap(&through, placed.object)
                    .unwrap();
                assert_eq!(wrap.mode, wpsio::float_layout::WrapMode::Through);
                assert_eq!(wrap.object, placed.object);
                assert_eq!(
                    members[0].corners[0],
                    (placed.object.left as f64, placed.object.top as f64)
                );
                let nested = &members[4];
                assert_eq!(nested.shape_id, 2054);
                let scale_x = (placed.object.right - placed.object.left) as f64 / 7978.;
                let expected_x = placed.object.left as f64 + (18328. - 16132.) * scale_x;
                assert!((nested.corners[0].0 - expected_x).abs() < 1e-6);
                assert!((nested.corners[0].1 - placed.object.top as f64).abs() < 1e-6);
                check_native_anchor_reflow(&sections[0].setup, &group.anchor);
            }
            _ => {}
        }
    }
    assert_eq!(files_with_modern_borders, 21, "pinned modern border coverage");
    assert!(field_count > 0, "the corpus must exercise native stored fields");
}

fn check_native_binding_mode(bytes: &[u8]) {
    use wpsio::page_layout::BinaryBindingMode;
    let WriterSource::Binary(mut source) = WriterSource::from_bytes(bytes).unwrap() else {
        panic!("expected binary WPS");
    };
    let old = &source.document().read_binary_page_sections().unwrap()[0].setup;
    let (mode, mirrored, top) = if old.mirrored_margins {
        (BinaryBindingMode::Top, false, true)
    } else {
        (BinaryBindingMode::Mirrored, true, false)
    };
    source.set_binding_mode(mode).unwrap();
    let output = source.to_bytes().unwrap();
    assert_eq!(output.len(), bytes.len());
    let changes: Vec<_> = bytes
        .iter()
        .zip(output.iter())
        .filter_map(|(&old, &new)| (old != new).then_some(old ^ new))
        .collect();
    assert!((1..=2).contains(&changes.len()));
    assert!(changes.iter().all(|change| matches!(change, 0x20 | 0x80)));
    let reopened = wpsio::WpsDocument::from_bytes(&output).unwrap();
    assert!(
        reopened
            .read_binary_page_sections()
            .unwrap()
            .iter()
            .all(|section| section.setup.mirrored_margins == mirrored
                && section.setup.gutter_at_top == top)
    );
}

fn check_native_anchor_reflow(
    setup: &wpsio::page_layout::PageSection,
    anchor: &wpsio::BinaryFloatingAnchor,
) {
    use std::num::NonZeroUsize;
    use wpsio::page_layout::{
        BinaryFloatHost, BinaryFloatPlacement, FloatReflowStop, MeasuredFloatPass, MeasuredLine,
        MeasuredParagraph, MeasuredSection, PlannedBlockFlow, paginate, reflow_binary_floats,
    };
    let frame = setup.column_rectangles(true).unwrap()[0];
    let capacity = frame.bottom - frame.top;
    let measure = |wrapped| {
        let paragraph = |height| MeasuredParagraph {
            lines: vec![MeasuredLine {
                height,
                break_before: None,
            }],
            flow: Default::default(),
            before: 0,
            after: 0,
        };
        let paragraphs = [
            paragraph(if wrapped { capacity } else { capacity / 100 }),
            paragraph(capacity / 100),
        ];
        let pages = paginate(&[MeasuredSection {
            setup,
            paragraphs: &paragraphs,
        }])
        .unwrap();
        MeasuredFloatPass {
            body: PlannedBlockFlow {
                pages,
                table_rows: Vec::new(),
            },
            // The native anchor supplies geometry. The host and measurements
            // are controlled here to reproduce a page change deterministically.
            hosts: vec![Some(BinaryFloatHost {
                section: 0,
                block: 1,
                line: 0,
                character_x: None,
            })],
            fixed: Vec::new(),
        }
    };
    let reflow = reflow_binary_floats(
        &[setup],
        &[anchor],
        measure(false),
        NonZeroUsize::new(4).unwrap(),
        |pass| {
            assert_eq!(pass.page_objects.iter().map(Vec::len).sum::<usize>(), 1);
            Ok(measure(true))
        },
    )
    .unwrap();
    assert_eq!(reflow.stop, FloatReflowStop::Stable);
    assert_eq!(
        reflow.layout.placements,
        [BinaryFloatPlacement::Placed { page: 1, object: 0 }]
    );
    assert!(reflow.layout.page_objects[0].is_empty());
    assert_eq!(
        reflow.layout.page_objects[1][0].object.top,
        reflow.layout.body.pages[1].lines[0].rect.top + 695960
    );
}

fn check_floating_table_pagination(
    table: &wpsio::BinaryTable,
    setup: &wpsio::page_layout::PageSection,
) {
    use std::num::NonZeroUsize;
    use wpsio::page_layout::{
        AnchoredFloatingTable, BinaryFloatHost, FloatReflowStop, FloatingTableFrame,
        FloatingTablePlacement, MeasuredFloatPass, MeasuredLine, MeasuredParagraph,
        MeasuredSection, MeasuredTableReflowPass, MeasuredTableRow, PlannedBlockFlow, paginate,
        reflow_binary_tables,
    };
    let position = table.rows[0].properties.floating_position().unwrap();
    let body = setup.column_rectangles(true).unwrap()[0];
    let band = 3 * (body.bottom - body.top) / 4;
    // Native anchors and row properties with bands chosen to force continuation.
    let bands = [band, band];
    let rows: Vec<_> = table
        .rows
        .iter()
        .map(|row| MeasuredTableRow::from_binary(row, &bands))
        .collect();
    let frames: Vec<_> = (0..2 * rows.len() + 2)
        .map(|page| {
            let available = setup.column_rectangles(page % 2 == 0).unwrap()[0];
            FloatingTableFrame {
                available,
                horizontal_reference: available,
                odd_page: page % 2 == 0,
            }
        })
        .collect();
    let width = (body.right - body.left) / 2;
    let plan = position.paginate(width, &rows, &frames, body).unwrap();
    assert!(plan.len() > 1);
    for item in &plan {
        let frame = frames[item.page];
        assert!(item.wrap.object.top >= frame.available.top);
        assert!(item.wrap.object.bottom <= frame.available.bottom);
        assert_eq!(item.wrap.object.right - item.wrap.object.left, width);
        assert_eq!(item.allow_overlap, position.allow_overlap);
    }
    let actual_bands: Vec<_> = plan
        .iter()
        .flat_map(|item| &item.rows)
        .filter(|row| !row.repeated)
        .flat_map(|row| row.bands.clone().map(|band| (row.row, band)))
        .collect();
    let expected: Vec<_> = (0..rows.len())
        .flat_map(|row| [(row, 0), (row, 1)])
        .collect();
    assert_eq!(actual_bands, expected);
    let tables = [AnchoredFloatingTable {
        position: &position,
        width,
        rows: &rows,
    }];
    let capacity = body.bottom - body.top;
    let measure = |wrapped| {
        let paragraph = |height| MeasuredParagraph {
            lines: vec![MeasuredLine {
                height,
                break_before: None,
            }],
            flow: Default::default(),
            before: 0,
            after: 0,
        };
        let paragraphs = [
            paragraph(if wrapped { capacity } else { capacity / 100 }),
            paragraph(capacity / 100),
        ];
        let pages = paginate(&[MeasuredSection {
            setup,
            paragraphs: &paragraphs,
        }])
        .unwrap();
        MeasuredTableReflowPass {
            floats: MeasuredFloatPass {
                body: PlannedBlockFlow {
                    pages,
                    table_rows: Vec::new(),
                },
                hosts: Vec::new(),
                fixed: Vec::new(),
            },
            // Keep the native table properties and change the measured host page.
            table_hosts: vec![Some(BinaryFloatHost {
                section: 0,
                block: 1,
                line: 0,
                character_x: None,
            })],
        }
    };
    let result = reflow_binary_tables(
        &[setup],
        &[],
        &tables,
        measure(false),
        NonZeroUsize::new(5).unwrap(),
        |_| Ok(measure(true)),
    )
    .unwrap();
    assert_eq!(result.stop, FloatReflowStop::Stable);
    assert!(result.layout.floats.page_objects[0].is_empty());
    let [FloatingTablePlacement::Placed(fragments)] = result.layout.tables.as_slice() else {
        panic!("expected the real WPS table to reflow");
    };
    assert!(fragments.len() > 1 && fragments.first().unwrap().page >= 1);
    assert_eq!(
        fragments
            .iter()
            .flat_map(|fragment| &fragment.rows)
            .filter(|row| !row.repeated)
            .flat_map(|row| row.bands.clone().map(|band| (row.row, band)))
            .collect::<Vec<_>>(),
        expected
    );
}

fn check_vertical_merge_pagination(
    table: &wpsio::BinaryTable,
    setup: &wpsio::page_layout::PageSection,
) {
    use wpsio::page_layout::{
        MeasuredBlock, MeasuredBlockSection, MeasuredTableRow, paginate_blocks,
    };
    let frame = setup.column_rectangles(true).unwrap()[0];
    let band = [(frame.bottom - frame.top) / 4];
    let rows: Vec<_> = table
        .rows
        .iter()
        .map(|row| MeasuredTableRow::from_binary(row, &band))
        .collect();
    let blocks = [MeasuredBlock::Table(&rows)];
    let plan = paginate_blocks(&[MeasuredBlockSection {
        setup,
        blocks: &blocks,
    }])
    .unwrap();
    let merges = table.position_vertical_merges(&plan, 0, 0).unwrap();
    let origin: Vec<_> = merges
        .iter()
        .filter(|item| item.origin == (0, 0) && !item.repeated)
        .collect();
    assert!(origin.len() >= 3);
    assert!(!origin.first().unwrap().continues_from_previous);
    assert!(!origin.last().unwrap().continues_on_next);
    for pair in origin.windows(2) {
        assert!(pair[0].continues_on_next && pair[1].continues_from_previous);
        assert_ne!(
            (pair[0].page, pair[0].column),
            (pair[1].page, pair[1].column)
        );
    }
    let actual_rows: Vec<_> = origin
        .iter()
        .flat_map(|item| {
            let rows = &plan.table_rows[item.row_fragments.clone()];
            assert_eq!(item.top, rows.first().unwrap().rect.top);
            assert_eq!(item.bottom, rows.last().unwrap().rect.bottom);
            rows.iter().map(|row| row.row)
        })
        .collect();
    assert_eq!(actual_rows, (0..11).collect::<Vec<_>>());
}

fn check_multicolumn_footnotes(setup: &wpsio::page_layout::PageSection) {
    use wpsio::page_layout::{
        AnchoredFootnote, FlowBreak, FootnoteDecorationHeights, FootnoteLayout, MeasuredBlock,
        MeasuredBlockSection, MeasuredFootnote, MeasuredFootnoteAnchor, MeasuredLine,
        MeasuredParagraph, MeasuredTableRow, PageColumns, SectionStart,
        paginate_blocks_with_footnote_decorations, paginate_blocks_with_footnote_layout,
        paginate_blocks_with_footnotes, paginate_blocks_with_page_footnote_reflow,
        paginate_continuous_blocks_with_footnotes,
    };
    let frames = setup.column_rectangles(true).unwrap();
    let height = (frames[0].bottom - frames[0].top) / 5;
    let paragraph = MeasuredParagraph {
        lines: vec![
            MeasuredLine {
                height,
                break_before: None,
            },
            MeasuredLine {
                height,
                break_before: Some(FlowBreak::Column),
            },
        ],
        flow: Default::default(),
        before: 0,
        after: 0,
    };
    let blocks = [MeasuredBlock::Paragraph(&paragraph)];
    let sections = [MeasuredBlockSection {
        setup,
        blocks: &blocks,
    }];
    // The sample supplies native column geometry. Use a controlled reference
    // in the second column because the source file has no footnote story.
    let note = MeasuredFootnote {
        section: 0,
        block: 0,
        line: 1,
        reference_cp: 11769,
        height,
    };
    let plan = paginate_blocks_with_footnotes(&sections, &[note], height).unwrap();
    assert_eq!(plan.body.pages.len(), 1);
    assert_eq!(plan.body.pages[0].lines[1].column, 1);
    assert_eq!(plan.footnotes[0].reference_cp, note.reference_cp);
    assert_eq!(
        plan.footnotes[0].rect.left,
        frames.iter().map(|frame| frame.left).min().unwrap()
    );
    assert_eq!(
        plan.footnotes[0].rect.right,
        frames.iter().map(|frame| frame.right).max().unwrap()
    );
    let column_plan = paginate_blocks_with_footnote_layout(
        &sections,
        &[AnchoredFootnote {
            section: 0,
            block: 0,
            anchor: MeasuredFootnoteAnchor::ParagraphLine(1),
            reference_cp: note.reference_cp,
            bands: &[height],
        }],
        FootnoteDecorationHeights {
            separator: height,
            ..FootnoteDecorationHeights::default()
        },
        FootnoteLayout::ColumnBottom,
    )
    .unwrap();
    let rect = column_plan.plan.footnotes[0].rect;
    assert_eq!((rect.left, rect.right), (frames[1].left, frames[1].right));
    assert_eq!(rect.bottom, frames[1].bottom);

    let unit = (frames[0].bottom - frames[0].top) / 20;
    let measured = MeasuredParagraph {
        lines: [5, 5, 4, 4, 2]
            .map(|height| MeasuredLine {
                height: height * unit,
                break_before: None,
            })
            .to_vec(),
        ..paragraph
    };
    let blocks = [MeasuredBlock::Paragraph(&measured)];
    let sections = [MeasuredBlockSection {
        setup,
        blocks: &blocks,
    }];
    let note = AnchoredFootnote {
        section: 0,
        block: 0,
        anchor: MeasuredFootnoteAnchor::ParagraphLine(4),
        reference_cp: note.reference_cp,
        bands: &[8 * unit],
    };
    let decorations = FootnoteDecorationHeights {
        separator: unit,
        ..FootnoteDecorationHeights::default()
    };
    let baseline =
        paginate_blocks_with_footnote_decorations(&sections, &[note], decorations).unwrap();
    assert_eq!(baseline.plan.footnotes[0].page, 1);
    let reflow =
        paginate_blocks_with_page_footnote_reflow(&sections, &[note], decorations, 4).unwrap();
    assert_eq!(reflow.plan.body.pages.len(), 1);
    assert_eq!(reflow.plan.footnotes[0].page, 0);
    assert_eq!(
        reflow.plan.body.pages[0]
            .lines
            .iter()
            .map(|line| line.column)
            .collect::<Vec<_>>(),
        [0, 0, 1, 1, 1]
    );
    let mut following = setup.clone();
    following.start = SectionStart::Continuous;
    following.columns = PageColumns::Equal { count: 1, space: 0 };
    let row_bands = [height];
    let rows = [MeasuredTableRow {
        bands: &row_bands,
        repeat_header: false,
        cannot_split: true,
    }];
    let first = [MeasuredBlock::Paragraph(&paragraph)];
    let second = [MeasuredBlock::Table(&rows)];
    let mixed = paginate_continuous_blocks_with_footnotes(
        &[
            MeasuredBlockSection {
                setup,
                blocks: &first,
            },
            MeasuredBlockSection {
                setup: &following,
                blocks: &second,
            },
        ],
        &[AnchoredFootnote {
            section: 1,
            anchor: MeasuredFootnoteAnchor::TableBand { row: 0, band: 0 },
            ..note
        }],
        decorations,
        FootnoteLayout::PageBottom,
    )
    .unwrap();
    assert_eq!(mixed.plan.body.pages.len(), 1);
    assert_eq!(
        mixed.plan.body.table_rows[0].rect.top,
        frames[0].top + height
    );
    assert_eq!(mixed.fixed_footnote_areas().len(), 1);
    let by_column = paginate_continuous_blocks_with_footnotes(
        &[
            MeasuredBlockSection {
                setup,
                blocks: &first,
            },
            MeasuredBlockSection {
                setup: &following,
                blocks: &second,
            },
        ],
        &[
            AnchoredFootnote {
                section: 0,
                block: 0,
                anchor: MeasuredFootnoteAnchor::ParagraphLine(0),
                reference_cp: note.reference_cp - 1,
                bands: &[unit],
            },
            AnchoredFootnote {
                section: 1,
                anchor: MeasuredFootnoteAnchor::TableBand { row: 0, band: 0 },
                ..note
            },
        ],
        decorations,
        FootnoteLayout::ColumnBottom,
    )
    .unwrap();
    assert_eq!(by_column.plan.body.pages.len(), 1);
    let old_note = by_column.plan.footnotes[0].rect;
    let new_note = by_column.plan.footnotes[1].rect;
    assert_eq!(
        (old_note.left, old_note.right),
        (frames[0].left, frames[0].right)
    );
    assert_eq!(old_note.bottom, by_column.plan.body.table_rows[0].rect.top);
    assert_eq!(
        (new_note.left, new_note.right),
        (frames[0].left, frames[1].right)
    );
    assert!(new_note.top > old_note.bottom);
}

fn check_continuous_columns(
    source: &mut wpsio::BinaryWriter<'_>,
    columns: &wpsio::page_layout::PageSection,
    next: &wpsio::page_layout::PageSection,
) {
    use wpsio::page_layout::{
        ColumnTailLine, ColumnTailParagraph, ColumnWidth, MeasuredLine, MeasuredParagraph,
        MeasuredSection, PageColumns, SectionStart,
    };
    assert_eq!(next.start, SectionStart::Continuous);
    let frames = columns.column_rectangles(true).unwrap();
    let frame = frames[0];
    assert_eq!(frames.len(), 2);
    let height = (frame.bottom - frame.top) / 10;
    let paragraph = MeasuredParagraph {
        lines: vec![MeasuredLine {
            height,
            break_before: None,
        }],
        flow: Default::default(),
        before: 0,
        after: 0,
    };
    let paragraphs = vec![paragraph.clone(); 6];
    let following = [paragraph];
    let sections = [
        MeasuredSection {
            setup: columns,
            paragraphs: &paragraphs,
        },
        MeasuredSection {
            setup: next,
            paragraphs: &following,
        },
    ];
    let original_len = source.to_bytes().unwrap().len();
    source.set_column_balancing(false).unwrap();
    let disabled_bytes = source.to_bytes().unwrap().into_owned();
    let WriterSource::Binary(disabled) = WriterSource::from_bytes(&disabled_bytes).unwrap() else {
        panic!("the edited document lost its binary Writer format");
    };
    assert!(!disabled.document().read_binary_column_balancing().unwrap());
    let unbalanced = disabled
        .document()
        .paginate_binary_paragraphs(&sections)
        .unwrap();
    assert!(unbalanced[0].lines.iter().all(|line| line.column == 0));

    source.set_column_balancing(true).unwrap();
    let enabled = source.to_bytes().unwrap();
    assert_eq!(enabled.len(), original_len);
    let mut changed = enabled
        .iter()
        .zip(&disabled_bytes)
        .filter(|(new, old)| new != old);
    assert!((1..=3).contains(&changed.clone().count()));
    assert!(changed.all(|(new, old)| new ^ old == 0x20));
    let WriterSource::Binary(enabled) = WriterSource::from_bytes(&enabled).unwrap() else {
        panic!("the edited document lost its binary Writer format");
    };
    assert!(enabled.document().read_binary_column_balancing().unwrap());
    assert_eq!(
        disabled.document().container.get("WpsCustomData"),
        enabled.document().container.get("WpsCustomData")
    );
    let balanced = enabled
        .document()
        .paginate_binary_paragraphs(&sections)
        .unwrap();
    assert_eq!(balanced.len(), 1);
    assert_eq!(
        balanced[0]
            .lines
            .iter()
            .map(|line| line.column)
            .collect::<Vec<_>>(),
        [0, 0, 0, 1, 1, 1, 0]
    );
    assert_eq!(balanced[0].lines[6].rect.top, frame.top + 3 * height);

    let mut unequal = columns.clone();
    let width = frame.right - frame.left;
    let delta = width / 3;
    unequal.columns = PageColumns::Custom(vec![
        ColumnWidth {
            width: width - delta,
            space_after: frames[1].left - frame.right,
        },
        ColumnWidth {
            width: frames[1].right - frames[1].left + delta,
            space_after: 0,
        },
    ]);
    let mut narrow = paragraphs.clone();
    for item in &mut narrow {
        item.lines.push(item.lines[0]);
    }
    let measured = [&narrow[..], &paragraphs[..]];
    assert!(
        disabled
            .document()
            .balance_binary_column_tail(&unequal, true, frame.top, &measured)
            .unwrap()
            .is_none()
    );
    let tail = enabled
        .document()
        .balance_binary_column_tail(&unequal, true, frame.top, &measured)
        .unwrap()
        .unwrap();
    assert_eq!(tail.bottom, frame.top + 4 * height);
    assert_eq!(tail.lines.iter().filter(|line| line.column == 0).count(), 4);
    assert_eq!(tail.lines.iter().filter(|line| line.column == 1).count(), 4);

    let doc = enabled.document();
    let native = doc.read_binary_page_sections().unwrap();
    let start = native[2].cp.start;
    let units: Vec<_> = doc.text.encode_utf16().collect();
    let offset = units[start as usize..native[2].cp.end as usize]
        .windows(12)
        .position(|run| {
            run.iter()
                .all(|&unit| char::from_u32(u32::from(unit)).is_some_and(|ch| !ch.is_control()))
                && run
                    .iter()
                    .any(|&unit| char::from_u32(u32::from(unit)).is_some_and(char::is_alphanumeric))
        })
        .unwrap() as u32;
    let cp = start + offset;
    let source_tail = [ColumnTailParagraph {
        source: cp..cp + 12,
        flow: Default::default(),
        before: 0,
        after: 0,
        has_manual_break: false,
    }];
    let result = doc
        .balance_binary_source_column_tail(
            &unequal,
            true,
            frame.top,
            &source_tail,
            |_, suffix, actual| {
                let advance = if actual < width { 2 } else { 4 };
                Ok(ColumnTailLine {
                    end: (suffix.start + advance).min(suffix.end),
                    height,
                })
            },
        )
        .unwrap()
        .unwrap();
    assert_eq!(result.bottom, frame.top + 2 * height);
    assert_eq!(
        result
            .lines
            .iter()
            .map(|line| (line.column, line.source.clone()))
            .collect::<Vec<_>>(),
        [
            (0, cp..cp + 2),
            (0, cp + 2..cp + 4),
            (1, cp + 4..cp + 8),
            (1, cp + 8..cp + 12)
        ]
    );
}

fn check_measured_pagination(table: &wpsio::BinaryTable, source: &wpsio::page_layout::PageSection) {
    use wpsio::page_layout::{
        AnchoredFootnote, EMU_PER_TWIP, MeasuredBlock, MeasuredBlockSection,
        MeasuredFootnoteAnchor, MeasuredTableRow, paginate_blocks,
        paginate_blocks_with_anchored_footnotes,
    };

    // Use the stored heights as a floor and a controlled viewport to exercise
    // pagination independently of the rendering application's font metrics.
    let bands: Vec<_> = table
        .rows
        .iter()
        .map(|row| {
            let height = match row.geometry().height {
                RowHeight::Exact(value) | RowHeight::AtLeast(value) => i64::from(value),
                RowHeight::Auto => 0,
            };
            [height.max(1200) * EMU_PER_TWIP]
        })
        .collect();
    let mut setup = source.clone();
    setup.height = setup.margins.top + setup.margins.bottom + 4800 * EMU_PER_TWIP;
    let mut rows: Vec<_> = table
        .rows
        .iter()
        .zip(&bands)
        .map(|(row, bands)| MeasuredTableRow::from_binary(row, bands))
        .collect();
    let plan = |rows: &[MeasuredTableRow<'_>]| {
        paginate_blocks(&[MeasuredBlockSection {
            setup: &setup,
            blocks: &[MeasuredBlock::Table(rows)],
        }])
        .unwrap()
    };
    let original = plan(&rows);
    assert!(original.pages.len() > 1);
    assert_eq!(original.table_rows.len(), table.rows.len());
    assert!(original.table_rows.iter().all(|row| !row.repeated));

    // Exercise the optional title with these same native rows and geometry.
    rows[0].repeat_header = true;
    let repeated = plan(&rows);
    assert_eq!(
        repeated
            .table_rows
            .iter()
            .filter(|row| !row.repeated)
            .count(),
        table.rows.len()
    );
    for page in 1..repeated.pages.len() {
        let mut page_rows = repeated.table_rows.iter().filter(|row| row.page == page);
        let header = page_rows.next().unwrap();
        assert!(header.repeated);
        assert_eq!(header.row, 0);
        assert!(page_rows.any(|row| !row.repeated));
    }

    let (cell_index, cell) = table.rows[0]
        .cells
        .iter()
        .enumerate()
        .find(|(_, cell)| !cell.text.is_empty())
        .unwrap();
    let reference_cp = cell.text.start;
    assert_eq!(table.cell_at(reference_cp), Some((0, cell_index)));
    assert_eq!(table.cell_at(cell.mark), None);
    let note = AnchoredFootnote {
        section: 0,
        block: 0,
        anchor: MeasuredFootnoteAnchor::TableBand { row: 0, band: 0 },
        reference_cp,
        bands: &[400 * EMU_PER_TWIP],
    };
    let with_note = paginate_blocks_with_anchored_footnotes(
        &[MeasuredBlockSection {
            setup: &setup,
            blocks: &[MeasuredBlock::Table(&rows)],
        }],
        &[note],
        80 * EMU_PER_TWIP,
        100 * EMU_PER_TWIP,
    )
    .unwrap();
    assert_eq!(with_note.footnotes.len(), 1);
    assert_eq!(with_note.footnotes[0].reference_cp, reference_cp);
    assert_eq!(with_note.footnotes[0].page, 0);
    assert_eq!(
        with_note
            .body
            .table_rows
            .iter()
            .filter(|row| row.page == 0)
            .count(),
        3
    );
    assert!(
        with_note
            .body
            .table_rows
            .iter()
            .any(|row| row.row == 0 && row.repeated)
    );
}


#[test]
#[ignore = "requires futian-01.wps and hbut-01.wps in WPSIO_NATIVE_SAMPLES"]
fn native_character_highlight_distinguishes_yellow_clear_and_absence() {
    use wpsio::{BinaryHighlight, CharAttr, sprm::win32::Color};

    let root = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    let yellow = Color { r: 255, g: 255, b: 0 };
    for (name, cp, expected) in [
        ("futian-01.wps", 635, Some(BinaryHighlight::Color(yellow))),
        ("futian-01.wps", 0, Some(BinaryHighlight::Cleared)),
        ("hbut-01.wps", 2965, None),
    ] {
        let input = fs::read(Path::new(&root).join(name)).unwrap();
        let WriterSource::Binary(writer) = WriterSource::from_bytes(&input).unwrap() else {
            panic!("{name}: expected native WPS");
        };
        let format = writer.document().resolve_formatting_at(cp).unwrap();
        assert_eq!(format.character_highlight().unwrap(), expected, "{name}: CP {cp}");
        let raw = format.character.iter().rev().find_map(|op| match op.attribute() {
            Some(CharAttr::Highlight(value)) => Some(value),
            _ => None,
        });
        assert_eq!(raw, expected, "{name}: character opcode");
        assert_eq!(writer.to_bytes().unwrap().as_ref(), input);
    }
}

#[test]
#[ignore = "requires hbut-01.wps and hbut-02.wps in WPSIO_NATIVE_SAMPLES"]
fn native_number_in_dash_matches_wps_cached_page_labels() {
    let root = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    for name in ["hbut-01.wps", "hbut-02.wps"] {
        let bytes = fs::read(Path::new(&root).join(name)).unwrap();
        let WriterSource::Binary(writer) = WriterSource::from_bytes(&bytes).unwrap() else {
            panic!("{name}: expected a native binary WPS file");
        };
        let doc = writer.document();
        let sections = doc.layout_sections().unwrap();
        let page_sections = doc.read_binary_page_sections().unwrap();
        let fields: Vec<_> = wpsio::fld::extract_fields(&doc.text)
            .into_iter()
            .filter(|field| field.instruction.split_whitespace().next() == Some("PAGE"))
            .collect();
        assert_eq!(fields.len(), 2, "{name}");
        for (field, (number, token)) in fields.iter().zip([(16, "- 16 -"), (17, "- 17 -")]) {
            assert_eq!(field.result, token, "{name}: stored WPS cache changed");
            assert_eq!(
                sections[0].binary_page_number_label(number).as_deref(),
                Some(field.result.as_str()),
                "{name}: computed page label differs from WPS cache"
            );
        }
        assert_eq!(page_sections[0].setup.page_number_start, Some(1), "{name}");
        assert_eq!(
            page_sections[0].setup.page_number_format.as_deref(),
            Some("numberInDash"),
            "{name}"
        );
    }
}

#[test]
#[ignore = "requires yantai-01.wps, hbut-01.wps and ujs-paper.wps in WPSIO_NATIVE_SAMPLES"]
fn native_custom_tab_stops_preserve_paragraph_and_footer_alignment() {
    use wpsio::{BinaryTabAlignment::{Center, Right}, BinaryTabLeader, BinaryTabStop};

    let root = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    let stop = |position_twips, alignment| BinaryTabStop {
        position_twips,
        alignment,
        leader: BinaryTabLeader::None,
    };
    for (name, cp, expected) in [
        ("yantai-01.wps", 0, vec![stop(4153, Center)]),
        ("hbut-01.wps", 4111, vec![stop(4153, Center), stop(8306, Right)]),
        (
            "ujs-paper.wps",
            15823,
            vec![stop(-6603, Right), stop(2232, Center), stop(4816, Right)],
        ),
    ] {
        let input = fs::read(Path::new(&root).join(name)).unwrap();
        let WriterSource::Binary(writer) = WriterSource::from_bytes(&input).unwrap() else {
            panic!("{name}: expected native WPS");
        };
        let format = writer.document().resolve_formatting_at(cp).unwrap();
        assert_eq!(format.custom_tab_stops().unwrap(), expected, "{name}");
        assert_eq!(writer.to_bytes().unwrap().as_ref(), input);
    }
}

#[test]
#[ignore = "requires the native WPS corpus in WPSIO_NATIVE_SAMPLES"]
fn native_line_spacing_preserves_exact_minimum_and_fractional_rules() {
    use wpsio::BinaryLineSpacing::{AtLeast, Exact, Multiple};

    let root = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    for (name, expected) in [
        ("futian-01.wps", &[(0, Exact(580))][..]),
        ("fujian-01.wps", &[(0, Multiple(240)), (140, AtLeast(240))]),
        ("futian-02.wps", &[(176, Multiple(360))]),
        ("ujs-paper.wps", &[(9864, AtLeast(0)), (26846, Multiple(281))]),
    ] {
        let input = fs::read(Path::new(&root).join(name)).unwrap();
        let WriterSource::Binary(writer) = WriterSource::from_bytes(&input).unwrap() else {
            panic!("{name}: expected native WPS");
        };
        let doc = writer.document();
        let formatting = doc.formatting().unwrap();
        for &(cp, rule) in expected {
            assert_eq!(
                formatting.resolve_at(doc, cp).unwrap().line_spacing().unwrap(),
                Some(rule),
                "{name} at UTF-16 CP {cp}",
            );
        }
        assert_eq!(writer.to_bytes().unwrap().as_ref(), input);
    }
}

#[test]
#[ignore = "requires guangan-02.wps and ujs-paper.wps in WPSIO_NATIVE_SAMPLES"]
fn native_character_hanging_indents_remain_negative() {
    use wpsio::sprm::ParaAttr;

    let root = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    for (name, cp, hundredths) in [
        ("guangan-02.wps", 325, -100),
        ("ujs-paper.wps", 3708, -200),
    ] {
        let input = fs::read(Path::new(&root).join(name)).unwrap();
        let WriterSource::Binary(writer) = WriterSource::from_bytes(&input).unwrap() else {
            panic!("{name}: expected native WPS");
        };
        let layers = writer.document().resolve_formatting_at(cp).unwrap();
        let first_line = layers
            .paragraph
            .iter()
            .rev()
            .find_map(|property| match property.paragraph_attribute() {
                Some(ParaAttr::IndentFirstChars(value)) => Some(value),
                _ => None,
            });
        assert_eq!(first_line, Some(hundredths), "{name}: CP {cp}");
        assert_eq!(writer.to_bytes().unwrap().as_ref(), input);
    }
}

#[test]
#[ignore = "requires ujs-paper.wps in WPSIO_NATIVE_SAMPLES"]
fn native_distributed_alignment_overrides_legacy_compression() {
    use wpsio::BinaryParagraphAlignment::{Distributed, LegacyJustifiedMedium};

    let root = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    let input = fs::read(Path::new(&root).join("ujs-paper.wps")).unwrap();
    let WriterSource::Binary(writer) = WriterSource::from_bytes(&input).unwrap() else {
        panic!("expected native WPS");
    };
    let doc = writer.document();
    assert_eq!(
        doc.resolve_paragraph_alignment_at(17407).unwrap(),
        Some(Distributed),
    );

    // The raw PAPX group has the same byte for both operands, and WPS
    // placed the older 0x2403 after the newer 0x2461.
    let formatting = doc.formatting().unwrap();
    let run = formatting
        .paragraphs
        .iter()
        .find(|r| r.cp.contains(&17407))
        .unwrap();
    let papx = wpsio::sprm::parse(&doc.paragraph_properties(&run.record).unwrap()).unwrap();
    let [.., logical, legacy] = papx.as_slice() else {
        panic!("expected paired alignment properties");
    };
    assert_eq!((logical.opcode, logical.operand.as_slice()), (0x2461, &[4][..]));
    assert_eq!((legacy.opcode, legacy.operand.as_slice()), (0x2403, &[4][..]));
    assert_eq!(
        wpsio::BinaryParagraphAlignment::from_property_group(std::slice::from_ref(legacy)).unwrap(),
        Some(LegacyJustifiedMedium),
    );
    assert_eq!(writer.to_bytes().unwrap().as_ref(), input);
}

#[test]
#[ignore = "requires futian-05.wps, yuexiu-05.wps and futian-01.wps in WPSIO_NATIVE_SAMPLES"]
fn native_paragraph_shading_keeps_automatic_white_and_absence_distinct() {
    use wpsio::{BinaryColorRef, BinaryParagraphShading::Modern, BinaryShading, ParaAttr};

    let root = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    for (name, cp, background) in [
        ("futian-05.wps", 49, Some(BinaryColorRef::Rgb([255; 3]))),
        ("yuexiu-05.wps", 28, Some(BinaryColorRef::Automatic)),
        ("futian-01.wps", 0, None),
    ] {
        let input = fs::read(Path::new(&root).join(name)).unwrap();
        let WriterSource::Binary(writer) = WriterSource::from_bytes(&input).unwrap() else {
            panic!("{name}: expected native WPS");
        };
        let format = writer.document().resolve_formatting_at(cp).unwrap();
        let expected = background.map(|background| BinaryShading {
            foreground: BinaryColorRef::Automatic,
            background,
            pattern: 0,
        });
        assert_eq!(
            format.paragraph_shading().unwrap(),
            expected.map(Modern),
            "{name} at UTF-16 CP {cp}",
        );
        let parsed_modern = format.paragraph.iter().find_map(|op| match op.paragraph_attribute() {
            Some(ParaAttr::ModernShading(shading)) => Some(shading),
            _ => None,
        });
        assert_eq!(parsed_modern, expected, "{name}: low-level decode");
        assert_eq!(writer.to_bytes().unwrap().as_ref(), input);
    }
}

#[test]
#[ignore = "requires yantai-02.wps, yuexiu-05.wps and futian-01.wps in WPSIO_NATIVE_SAMPLES"]
fn native_paragraph_borders_keep_stored_spacing_even_without_a_line() {
    use wpsio::{BinaryColorRef, BinaryParagraphBorder::Modern, BinaryParagraphBorderStyle, BinaryParagraphBorders};

    let root = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    let no_line = |spacing_points| Some(Modern(BinaryParagraphBorderStyle::Specified {
        color: BinaryColorRef::Automatic, line_type: 0, raw_width: 0, spacing_points,
        shadow: false, frame: false,
    }));
    for (name, cp, expected) in [
        ("yantai-02.wps", 685, BinaryParagraphBorders {
            top: no_line(1), left: no_line(4), bottom: no_line(1), right: no_line(4),
            ..BinaryParagraphBorders::default()
        }),
        ("yuexiu-05.wps", 28, BinaryParagraphBorders {
            top: no_line(0), left: no_line(0), bottom: no_line(0), right: no_line(0),
            between: no_line(0), bar: None,
        }),
        ("futian-01.wps", 0, BinaryParagraphBorders::default()),
    ] {
        let input = fs::read(Path::new(&root).join(name)).unwrap();
        let WriterSource::Binary(writer) = WriterSource::from_bytes(&input).unwrap() else {
            panic!("{name}: expected native WPS");
        };
        let format = writer.document().resolve_formatting_at(cp).unwrap();
        assert_eq!(format.paragraph_borders().unwrap(), expected, "{name}: UTF-16 CP {cp}");
        assert_eq!(writer.to_bytes().unwrap().as_ref(), input);
    }
}

#[test]
#[ignore = "requires hbut-01.wps, ujs-paper.wps, futian-05.wps and yuexiu-02.wps"]
fn native_character_color_preserves_automatic_reset_and_full_rgb() {
    use wpsio::{BinaryColorRef::{Automatic, Rgb}, CharAttr};

    let root = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    for (name, cp, expected) in [
        ("hbut-01.wps", 2965, Some(Automatic)),
        ("ujs-paper.wps", 112, Some(Rgb([255, 0, 0]))),
        ("ujs-paper.wps", 9638, Some(Rgb([0, 66, 118]))),
        ("futian-05.wps", 42, Some(Rgb([0, 0, 0]))),
        ("yuexiu-02.wps", 18, None),
    ] {
        let input = fs::read(Path::new(&root).join(name)).unwrap();
        let WriterSource::Binary(writer) = WriterSource::from_bytes(&input).unwrap() else {
            panic!("{name}: expected native WPS");
        };
        let format = writer.document().resolve_formatting_at(cp).unwrap();
        assert_eq!(
            format.character_color().unwrap(),
            expected,
            "{name} at UTF-16 CP {cp}",
        );
        if expected == Some(Automatic) {
            let mut stored_colors = format.character.iter().rev().filter_map(|op| match op.attribute() {
                attr @ Some(CharAttr::AutomaticColor | CharAttr::Color(_)) => attr,
                _ => None,
            });
            assert_eq!(stored_colors.next(), Some(CharAttr::AutomaticColor));
            assert!(stored_colors.any(|attr| matches!(attr, CharAttr::Color(color) if color.r == 255)));
        }
        assert_eq!(writer.to_bytes().unwrap().as_ref(), input);
    }
}

#[test]
#[ignore = "requires guangan-02.wps, ujs-paper.wps, futian-03.wps and yuexiu-03.wps"]
fn native_character_script_and_baseline_keep_resets_and_signed_offsets() {
    use wpsio::BinaryScriptPosition::{Normal, Subscript, Superscript};

    let root = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    for (name, scripts, baselines) in [
        ("guangan-02.wps", &[(156, Superscript)][..], &[][..]),
        ("ujs-paper.wps", &[(5181, Superscript), (15972, Subscript)], &[(17538, -28), (26900, 4)]),
        ("futian-03.wps", &[(0, Normal)], &[]),
        ("yuexiu-03.wps", &[], &[(4, 5)]),
    ] {
        let input = fs::read(Path::new(&root).join(name)).unwrap();
        let WriterSource::Binary(writer) = WriterSource::from_bytes(&input).unwrap() else {
            panic!("{name}: expected native WPS");
        };
        let doc = writer.document();
        let formatting = doc.formatting().unwrap();
        let position = |cp| formatting.resolve_at(doc, cp).unwrap().character_position().unwrap();
        for &(cp, script) in scripts {
            assert_eq!(position(cp).script, Some(script), "{name}: script at CP {cp}");
        }
        for &(cp, baseline) in baselines {
            assert_eq!(position(cp).baseline_half_points, Some(baseline), "{name}: baseline at CP {cp}");
        }
        assert_eq!(writer.to_bytes().unwrap().as_ref(), input);
    }
}

#[test]
#[ignore = "requires the native WPS corpus in WPSIO_NATIVE_SAMPLES"]
fn native_character_spacing_preserves_tracking_scale_and_kerning() {
    use wpsio::BinaryCharacterSpacing;

    let root = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    let values = |tracking_twips, scale_percent, kerning_min_half_points| BinaryCharacterSpacing {
        tracking_twips,
        scale_percent,
        kerning_min_half_points,
    };
    for (name, cp, expected) in [
        ("yuexiu-03.wps", 34, values(Some(20), Some(135), Some(2))),
        ("guangan-02.wps", 4, values(Some(-11), Some(96), Some(0))),
        ("futian-04.wps", 4, values(None, None, Some(44))),
        ("yuexiu-06.wps", 491, values(None, Some(80), Some(2))),
        ("futian-01.wps", 0, values(Some(0), None, Some(2))),
    ] {
        let input = fs::read(Path::new(&root).join(name)).unwrap();
        let WriterSource::Binary(writer) = WriterSource::from_bytes(&input).unwrap() else {
            panic!("{name}: expected native WPS");
        };
        let format = writer.document().resolve_formatting_at(cp).unwrap();
        assert_eq!(format.character_spacing().unwrap(), expected, "{name}: CP {cp}");
        assert_eq!(writer.to_bytes().unwrap().as_ref(), input);
    }
}

#[test]
#[ignore = "requires futian-05.wps, futian-01.wps and hbut-01.wps in WPSIO_NATIVE_SAMPLES"]
fn native_character_shading_distinguishes_white_automatic_and_absence() {
    use wpsio::{BinaryCharacterShading::{Legacy, Modern}, BinaryColorRef::{Automatic, Rgb}, BinaryHighlight, BinaryShading, CharAttr};

    let root = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    for (name, cp, shading, highlight) in [
        ("futian-05.wps", 42, Some((256, Rgb([255; 3]))), None),
        ("futian-01.wps", 0, Some((0, Automatic)), Some(BinaryHighlight::Cleared)),
        ("hbut-01.wps", 2965, None, None),
    ] {
        let input = fs::read(Path::new(&root).join(name)).unwrap();
        let WriterSource::Binary(writer) = WriterSource::from_bytes(&input).unwrap() else {
            panic!("{name}: expected native WPS");
        };
        let format = writer.document().resolve_formatting_at(cp).unwrap();
        let modern = shading.map(|(_, background)| Modern(BinaryShading {
            foreground: Automatic,
            background,
            pattern: 0,
        }));
        let raw: Vec<_> = format.character.iter().filter_map(|op| match op.attribute() {
            Some(CharAttr::Shading(value)) => Some(value),
            _ => None,
        }).collect();
        let expected: Vec<_> = shading
            .map(|(packed, _)| Legacy(packed))
            .into_iter()
            .chain(modern)
            .collect();
        assert_eq!(raw, expected, "{name}: stored character shading at CP {cp}");
        assert_eq!(format.character_shading().unwrap(), modern, "{name}: CP {cp}");
        assert_eq!(format.character_highlight().unwrap(), highlight, "{name}: separate highlight");
        assert_eq!(writer.to_bytes().unwrap().as_ref(), input);
    }
}

#[test]
#[ignore = "requires yuexiu-02/03.wps, hbut-01.wps and futian-01.wps in WPSIO_NATIVE_SAMPLES"]
fn native_character_underline_keeps_single_clear_and_automatic_color() {
    use wpsio::{BinaryCharacterUnderline, BinaryColorRef::Automatic, BinaryUnderlineKind::{Cleared, Single}, CharAttr};

    let root = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    for (name, cp, kind, color) in [
        ("yuexiu-02.wps", 18, Some(Single), Some(Automatic)),
        ("yuexiu-03.wps", 14, Some(Single), Some(Automatic)),
        ("hbut-01.wps", 2965, Some(Single), None),
        ("futian-01.wps", 4, Some(Cleared), None),
        ("futian-01.wps", 0, None, None),
    ] {
        let input = fs::read(Path::new(&root).join(name)).unwrap();
        let WriterSource::Binary(writer) = WriterSource::from_bytes(&input).unwrap() else {
            panic!("{name}: expected native WPS");
        };
        let format = writer.document().resolve_formatting_at(cp).unwrap();
        assert_eq!(
            format.character_underline().unwrap(),
            BinaryCharacterUnderline { kind, color },
            "{name}: CP {cp}",
        );
        let raw = format.character.iter().rev().find_map(|op| match op.attribute() {
            Some(CharAttr::UnderlineColor(value)) => Some(value),
            _ => None,
        });
        assert_eq!(raw, color, "{name}: stored underline COLORREF at CP {cp}");
        assert_eq!(writer.to_bytes().unwrap().as_ref(), input);
    }
}

#[test]
#[ignore = "requires futian-01.wps in WPSIO_NATIVE_SAMPLES"]
fn native_all_caps_false_is_not_the_east_asian_hint() {
    let root = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    let input = fs::read(Path::new(&root).join("futian-01.wps")).unwrap();
    let WriterSource::Binary(writer) = WriterSource::from_bytes(&input).unwrap() else {
        panic!("expected native WPS");
    };
    let format = writer.document().resolve_formatting_at(0).unwrap();
    let result = format.character_visibility().unwrap();
    assert_eq!(result.all_caps, Some(false));
    assert_eq!(result.small_caps, None);
    assert_eq!(result.hidden, None);
    assert!(format.character.iter().any(|op| op.opcode == 0x286f && op.operand == [1]));
    assert_eq!(writer.to_bytes().unwrap().as_ref(), input);
}

#[test]
#[ignore = "requires futian-01.wps in WPSIO_NATIVE_SAMPLES"]
fn native_single_strike_explicitly_off() {
    let root = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    let input = fs::read(Path::new(&root).join("futian-01.wps")).unwrap();
    let WriterSource::Binary(writer) = WriterSource::from_bytes(&input).unwrap() else {
        panic!("expected native WPS");
    };
    for cp in [425, 438, 446] {
        let format = writer.document().resolve_formatting_at(cp).unwrap();
        assert_eq!(format.character_strike().unwrap(), wpsio::BinaryCharacterStrike {
            single: Some(false),
            double: None,
        }, "CP {cp}");
    }
    assert_eq!(writer.to_bytes().unwrap().as_ref(), input);
}

#[test]
#[ignore = "requires zhongshan-04.wps and zhuhai-03.wps in WPSIO_NATIVE_SAMPLES"]
fn native_page_border_separates_no_line_and_page_edge_placement() {
    use wpsio::layout::{
        BinaryPageBorder, BinaryPageBorderDepth, BinaryPageBorderOffset, BinaryPageBorderScope,
    };
    use wpsio::{BinaryColorRef, BinaryParagraphBorderStyle};

    let root = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    for (name, explicit_no_line) in [("zhongshan-04.wps", true), ("zhuhai-03.wps", false)] {
        let input = fs::read(Path::new(&root).join(name)).unwrap();
        let WriterSource::Binary(writer) = WriterSource::from_bytes(&input).unwrap() else {
            panic!("{name}: expected native WPS");
        };
        let actual = writer.document().layout_sections().unwrap()[0].page_borders().unwrap();
        let edges = [actual.top, actual.left, actual.bottom, actual.right];
        if explicit_no_line {
            let no_line = Some(BinaryPageBorder::Modern(BinaryParagraphBorderStyle::Specified {
                color: BinaryColorRef::Automatic,
                line_type: 0,
                raw_width: 0,
                spacing_points: 0,
                shadow: false,
                frame: false,
            }));
            assert_eq!(edges, [no_line; 4]);
            assert!(actual.placement.is_none());
        } else {
            assert_eq!(edges, [None; 4]);
            let placement = actual.placement.unwrap();
            assert_eq!(placement.scope, BinaryPageBorderScope::AllPages);
            assert_eq!(placement.depth, BinaryPageBorderDepth::InFront);
            assert_eq!(placement.offset, BinaryPageBorderOffset::FromPageEdge);
            assert_eq!(placement.raw, 32);
        }
        assert_eq!(writer.to_bytes().unwrap().as_ref(), input);
    }
}

#[test]
#[ignore = "requires ujs-paper.wps and futian-01.wps in WPSIO_NATIVE_SAMPLES"]
fn native_named_styles_keep_next_link_and_quick_flags() {
    use wpsio::stsh::{BinaryStyleKind, BinaryStyleLink};

    let root = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    for name in ["ujs-paper.wps", "futian-01.wps"] {
        let input = fs::read(Path::new(&root).join(name)).unwrap();
        let WriterSource::Binary(writer) = WriterSource::from_bytes(&input).unwrap() else {
            panic!("{name}: expected native WPS");
        };
        let styles = writer.document().binary_named_style_metadata().unwrap().unwrap();
        let style = |id| styles.iter().find(|style| style.istd == id).unwrap();
        if name == "ujs-paper.wps" {
            let heading = style(2);
            let linked = style(15);
            assert_eq!(heading.name, "标题 2");
            assert_eq!(heading.kind, BinaryStyleKind::Paragraph);
            assert_eq!(heading.next_paragraph_style, Some(0));
            assert_eq!(heading.linked_style, BinaryStyleLink::Linked(15));
            assert!(heading.quick_style);
            assert_eq!(linked.kind, BinaryStyleKind::Character);
            assert_eq!(linked.next_paragraph_style, None);
            assert_eq!(linked.linked_style, BinaryStyleLink::Linked(2));
            assert!(!linked.quick_style);
        } else {
            assert_eq!(style(0).next_paragraph_style, Some(1));
            assert_eq!(style(1).next_paragraph_style, Some(0));
            assert_eq!(style(1).linked_style, BinaryStyleLink::Unlinked);
            assert!(style(1).quick_style);
        }
        assert_eq!(writer.to_bytes().unwrap().as_ref(), input);
    }
}

#[test]
#[ignore = "requires ujs-paper.wps in WPSIO_NATIVE_SAMPLES"]
fn native_wps_without_comments_has_no_phantom_markers() {
    let dir = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    let bytes = fs::read(Path::new(&dir).join("ujs-paper.wps")).unwrap();
    let WriterSource::Binary(source) = WriterSource::from_bytes(&bytes).unwrap() else {
        panic!("expected native WPS");
    };
    // This native document contains named comment styles, but no comments.
    assert!(source.document().read_binary_comments().unwrap().is_empty());
    assert_eq!(source.to_bytes().unwrap().as_ref(), bytes);
}

#[test]
#[ignore = "requires zhuhai-03.wps and yantai-01.wps in WPSIO_NATIVE_SAMPLES"]
fn native_textboxes_keep_main_and_header_shape_ids_and_cp_ranges() {
    use wpsio::{BinaryTextbox, BinaryTextboxStory};

    let dir = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    for (name, story, expected) in [
        ("zhuhai-03.wps", BinaryTextboxStory::Main, vec![
            (2052, 30..38), (2054, 38..62), (2055, 62..80), (2056, 80..95),
            (2057, 95..127), (2058, 127..144), (2064, 144..158), (2067, 158..181),
        ]),
        ("yantai-01.wps", BinaryTextboxStory::Header, vec![(2049, 705..738)]),
    ] {
        let bytes = fs::read(Path::new(&dir).join(name)).unwrap();
        let WriterSource::Binary(source) = WriterSource::from_bytes(&bytes).unwrap() else {
            panic!("{name}: expected native WPS");
        };
        let expected = expected.into_iter().map(|(shape_id, body)| {
            BinaryTextbox { story, shape_id, body }
        }).collect::<Vec<_>>();
        assert_eq!(source.document().read_binary_textboxes().unwrap(), expected, "{name}");
        assert_eq!(source.to_bytes().unwrap().as_ref(), bytes);
    }
}

#[test]
#[ignore = "requires futian-01.wps in WPSIO_NATIVE_SAMPLES"]
fn native_page_direction_can_be_unspecified() {
    let dir = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    let bytes = fs::read(Path::new(&dir).join("futian-01.wps")).unwrap();
    let WriterSource::Binary(source) = WriterSource::from_bytes(&bytes).unwrap() else {
        panic!("expected native WPS");
    };
    let sections = source.document().read_binary_page_sections().unwrap();
    assert_eq!(sections[0].text_flow, None);
    assert_eq!(sections[0].setup.text_direction, None);
    assert_eq!(source.to_bytes().unwrap().as_ref(), bytes);
}

#[test]
#[ignore = "requires the pinned Jiangsu University WPS thesis template"]
fn native_ujs_locates_eight_embedded_equations_without_opening_them() {
    let dir = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    let bytes = fs::read(Path::new(&dir).join("ujs-paper.wps")).unwrap();
    let WriterSource::Binary(writer) = WriterSource::from_bytes(&bytes).unwrap() else {
        panic!("not a binary Writer document");
    };
    let equations = writer.read_binary_equation_references().unwrap();
    assert_eq!(
        equations.iter().map(|x| x.separator_cp).collect::<Vec<_>>(),
        [15_848, 15_943, 16_720, 16_762, 17_432, 17_469, 17_497, 17_537]
    );
    assert_eq!(
        equations.iter().map(|x| x.storage_id).collect::<Vec<_>>(),
        (1_234_567_890..=1_234_567_897).collect::<Vec<_>>()
    );
    assert_eq!(
        equations.iter().map(|x| x.native_stream_len).collect::<Vec<_>>(),
        [404, 347, 375, 416, 551, 926, 532, 776]
    );
    assert_eq!(writer.to_bytes().unwrap().as_ref(), bytes);
}

#[test]
#[ignore = "requires wuhan-long-table.wps from tests/native_wps_samples.tsv"]
fn native_wuhan_long_table_preserves_mixed_grid_and_vertical_merge() {
    let dir = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    let bytes = fs::read(Path::new(&dir).join("wuhan-long-table.wps")).unwrap();
    let WriterSource::Binary(source) = WriterSource::from_bytes(&bytes).unwrap() else {
        panic!("expected native binary WPS");
    };
    let doc = source.document();
    let ts = doc.table_structure().unwrap();
    let mut matches = ts
        .iter()
        .enumerate()
        .filter(|(_, t)| t.depth == 1 && t.cp == (1489..149408));
    let (table_index, table) = matches.next().unwrap();
    assert!(matches.next().is_none());
    assert_eq!(table.grid_edges, [-15, 540, 587, 8054, 9494]);
    assert_eq!(table.rows.len(), 3224);
    let cells = |row: usize| {
        table.rows[row]
            .cells
            .iter()
            .map(|c| (c.columns.clone().unwrap(), c.edges.unwrap()))
            .collect::<Vec<_>>()
    };
    assert_eq!(cells(0), [(0..4, (-15, 9494))]);
    assert_eq!(
        cells(130),
        [(0..1, (-15, 540)), (1..3, (540, 8054)), (3..4, (8054, 9494))]
    );
    assert_eq!(
        cells(3223),
        [(0..2, (-15, 587)), (2..3, (587, 8054)), (3..4, (8054, 9494))]
    );
    assert_eq!(table.rows[133].cp, 5040..5062);
    assert_eq!(table.rows[134].cp, 5062..5085);
    assert_eq!(table.rows[105].properties.repeat_header, None);
    assert_eq!(table.rows[140].properties.repeat_header, None);
    let units = doc.text.encode_utf16().collect::<Vec<_>>();
    for i in [105, 140] {
        let range = &table.rows[i].cells[0].text;
        assert_eq!(
            String::from_utf16_lossy(&units[range.start as usize..range.end as usize]),
            "序号"
        );
    }
    let root = &table.rows[2443].cells[0];
    let tail = &table.rows[2444].cells[0];
    assert_eq!(root.row_span, 2);
    assert_eq!(root.merged_into, None);
    assert_eq!(
        tail.merged_into,
        Some(wpsio::TableCellAddress {
            table: table_index,
            row: 2443,
            cell: 0,
        })
    );
    assert_eq!(root.columns, tail.columns);
    assert_eq!(root.flags.map(|flags| (flags >> 5) & 3), Some(3));
    assert_eq!(tail.flags.map(|flags| (flags >> 5) & 3), Some(1));
    assert_eq!(source.to_bytes().unwrap().as_ref(), bytes);
}

#[test]
#[ignore = "requires the native WPS corpus in WPSIO_NATIVE_SAMPLES"]
fn native_direct_line_spacing_edit_preserves_other_binary_content() {
    use wpsio::BinaryLineSpacing::{AtLeast, Exact, Multiple};

    let root = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    for (name, start, mark, before, after) in [
        ("futian-01.wps", 0, 3, Exact(580), Exact(579)),
        ("fujian-01.wps", 0, 0, Multiple(240), Multiple(241)),
        ("futian-02.wps", 176, 176, Multiple(360), Multiple(361)),
        ("ujs-paper.wps", 5178, 5195, AtLeast(223), AtLeast(224)),
        ("yuexiu-02.wps", 4, 9, Multiple(248), Multiple(249)),
    ] {
        let original = fs::read(Path::new(&root).join(name)).unwrap();
        let WriterSource::Binary(mut w) = WriterSource::from_bytes(&original).unwrap() else {
            panic!("{name}: expected native WPS");
        };
        let baseline = w.document().clone();
        assert!(baseline.container.get("WpsCustomData").is_some(), "{name}");
        let formatting = baseline.formatting().unwrap();
        for cp in [start, mark] {
            assert_eq!(
                formatting
                    .resolve_at(&baseline, cp)
                    .unwrap()
                    .line_spacing()
                    .unwrap(),
                Some(before),
                "{name} at {cp}"
            );
        }
        w.set_paragraph_line_spacing(mark, before)
            .unwrap_or_else(|e| panic!("{name}:{mark} of {} {e}", baseline.fib.ccp_text));
        assert_eq!(w.to_bytes().unwrap().as_ref(), original);
        w.set_paragraph_line_spacing(mark, after).unwrap();
        let changed = w.to_bytes().unwrap();
        assert_eq!(changed.len(), original.len());
        assert_eq!(
            changed
                .iter()
                .zip(&original)
                .filter(|(a, b)| a != b)
                .count(),
            1,
            "{name} at {mark}"
        );
        let WriterSource::Binary(mut reopened) = WriterSource::from_bytes(&changed).unwrap() else {
            panic!("{name}: expected binary result");
        };
        let doc = reopened.document();
        let output = doc.formatting().unwrap();
        assert_eq!(doc.text, baseline.text);
        assert_eq!(output.characters, formatting.characters);
        for cp in [start, mark] {
            assert_eq!(
                output.resolve_at(doc, cp).unwrap().line_spacing().unwrap(),
                Some(after),
                "{name} at {cp}"
            );
        }
        for p in &formatting.paragraphs {
            let cp = p.cp.start;
            let mut was = formatting.resolve_at(&baseline, cp).unwrap();
            let mut now = output.resolve_at(doc, cp).unwrap();
            if p.cp.contains(&mark) {
                assert_eq!(now.line_spacing().unwrap(), Some(after));
                was.paragraph.retain(|op| op.opcode != 0x6412);
                now.paragraph.retain(|op| op.opcode != 0x6412);
            }
            assert_eq!(was, now, "{name} other formatting at {cp}");
        }
        reopened.set_paragraph_line_spacing(mark, before).unwrap();
        assert_eq!(reopened.to_bytes().unwrap().as_ref(), original, "{name}");
    }

    let original = fs::read(Path::new(&root).join("ujs-paper.wps")).unwrap();
    let WriterSource::Binary(mut w) = WriterSource::from_bytes(&original).unwrap() else {
        panic!("expected native WPS");
    };
    assert_eq!(
        w.document()
            .resolve_formatting_at(9958)
            .unwrap()
            .line_spacing()
            .unwrap(),
        Some(AtLeast(0))
    );
    assert!(
        w.set_paragraph_line_spacing(9958, AtLeast(1)).is_err(),
        "inherited minimum"
    );
    assert!(26898 >= w.document().fib.ccp_text);
    assert_eq!(
        w.document()
            .resolve_formatting_at(26898)
            .unwrap()
            .line_spacing()
            .unwrap(),
        Some(Multiple(281))
    );
    assert!(
        w.set_paragraph_line_spacing(26898, Multiple(282)).is_err(),
        "non-main story"
    );
    assert_eq!(w.to_bytes().unwrap().as_ref(), original);
}
