//! Direct placement runs do not split binary tables or change their source addresses.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;
use wpsio::{
    BinaryRow, BinaryRowPlacement as Placement, BinaryTable, Sprm, TableRowProperties,
    WriterSource, float_layout::AnchorOffset,
};

type Operands<'a> = &'a [(u16, &'a [u8])];

fn row(index: u32, operands: Operands<'_>) -> BinaryRow {
    BinaryRow {
        cp: index * 4..index * 4 + 4,
        cells: Vec::new(),
        properties: TableRowProperties {
            depth: 1,
            column_boundaries: Some(vec![0, 1000]),
            repeat_header: None,
            cannot_split: None,
            height: None,
            modifiers: operands.iter().map(|(opcode, bytes)| Sprm {
                opcode: *opcode,
                operand: bytes.to_vec(),
            }).collect(),
        },
    }
}

#[test]
fn direct_placement_does_not_guess_when_anchor_evidence_is_incomplete() {
    assert_eq!(
        row(0, &[(0xf614, &[3, 0, 0]), (0x563a, &[0x0b, 0])]).properties.direct_placement(),
        Placement::Unspecified
    );
    let malformed: &[Operands<'_>] = &[
        &[(0x360d, &[0x90])],
        &[(0x940f, &[4, 0])],
        &[(0x360d, &[0xc0]), (0x940f, &[4, 0])],
        &[(0x360d, &[0x90, 0]), (0x940f, &[4, 0])],
        &[(0x360d, &[0x90]), (0x940f, &[4])],
        &[(0x360d, &[0x90]), (0x940f, &[4, 0]), (0x9410, &[4])],
        &[(0x360d, &[0x90]), (0x940f, &[4, 0]), (0x3465, &[2])],
    ];
    for operands in malformed {
        assert_eq!(row(0, operands).properties.direct_placement(), Placement::Unresolved);
    }
    assert_eq!(
        row(0, &[(0x360d, &[0x90]), (0x940f, &[4, 0]), (0x940f, &[0, 0])])
            .properties.direct_placement(),
        Placement::Inline
    );
    let anchor = row(0, &[(0x360d, &[0x90]), (0x940f, &[0xfc, 0xff])]);
    let Placement::Floating(position) = anchor.properties.direct_placement() else {
        panic!("valid page anchor");
    };
    assert_eq!(position.vertical.offset, AnchorOffset::Align("top".into()));
}

#[test]
fn consecutive_rows_are_grouped_by_evidence_without_mutating_a_table() {
    let floating: &[(u16, &[u8])] = &[(0x360d, &[0x90]), (0x940e, &[20, 0]), (0x940f, &[81, 0])];
    let with_width = &[floating[0], floating[1], floating[2], (0xf614, &[3, 0, 0])];
    let moved = &[floating[0], floating[1], (0x940f, &[82, 0])];
    let mut table = BinaryTable {
        cp: 0..24,
        depth: 1,
        parent: None,
        grid_edges: vec![0, 1000],
        rows: vec![row(0, &[]), row(1, floating), row(2, with_width), row(3, moved),
                   row(4, &[(0x940f, &[0, 0])]), row(5, &[(0x3615, &[1])])],
    };
    let saved = table.clone();
    let runs = table.direct_placement_runs();
    assert_eq!(runs.iter().map(|r| r.rows.clone()).collect::<Vec<_>>(), [0..1, 1..3, 3..4, 4..5, 5..6]);
    assert_eq!(runs[0].placement, Placement::Unspecified);
    assert!(matches!(runs[1].placement, Placement::Floating(_)));
    assert_ne!(runs[1].placement, runs[2].placement);
    assert_eq!(runs[3].placement, Placement::Inline);
    assert_eq!(runs[4].placement, Placement::Unspecified);
    assert_eq!(table, saved);
    table.rows.clear();
    assert!(table.direct_placement_runs().is_empty());
}

fn read_tables(variable: &str, file: &str) -> Vec<BinaryTable> {
    let dir = std::env::var_os(variable).expect("pinned sample directory");
    let bytes = std::fs::read(Path::new(&dir).join(file)).unwrap();
    let WriterSource::Binary(doc) = WriterSource::from_bytes(&bytes).unwrap() else {
        panic!("expected a native binary Writer document");
    };
    assert_eq!(doc.to_bytes().unwrap().as_ref(), bytes);
    doc.document().table_structure().unwrap()
}

#[test]
#[ignore = "requires the hash-verified public Wuhan WPS in WPSIO_NATIVE_SAMPLES"]
fn native_wuhan_publisher_float_is_visible_without_changing_table_addresses() {
    let tables = read_tables("WPSIO_NATIVE_SAMPLES", "wuhan-publisher-float.wps");
    let table = tables.iter().find(|t| t.cp == (2827..3761)).unwrap();
    let old = table.clone();
    assert_eq!(table.rows.len(), 20);
    assert_eq!(table.grid_edges, [-108, 605, 6380, 8713, 8737]);
    assert_eq!(table.cell_at(3716), Some((19, 0)));
    assert_eq!(table.rows[19].cp, 3716..3761);
    assert_eq!(table.rows[19].cells[0].edges, Some((-108, 8737)));
    let runs = table.direct_placement_runs();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].rows, 0..19);
    assert_eq!(runs[0].placement, Placement::Unspecified);
    assert_eq!(runs[1].rows, 19..20);
    let Placement::Floating(position) = &runs[1].placement else { panic!("publisher has a page anchor"); };
    assert_eq!(position.horizontal.relative_from, "page");
    assert_eq!(position.vertical.relative_from, "page");
    assert_eq!(position.horizontal.offset, AnchorOffset::Emu(1_067_435));
    assert_eq!(position.vertical.offset, AnchorOffset::Emu(8_712_835));
    assert!(!position.allow_overlap);
    assert_eq!(*table, old);
}

#[test]
#[ignore = "requires the pinned binary Word samples in WPSIO_COMPLEX_SAMPLES"]
fn compatible_floating_tables_keep_their_source_rows() {
    let cases = [
        ("floating-table-section-columns.doc", 6..15, "paragraph", AnchorOffset::Emu(-55_880), 7, (0, 1)),
        ("floattable-footnote.doc", 13..16, "page", AnchorOffset::Align("center".into()), 13, (0, 0)),
    ];
    for (file, cp, reference, offset, text_cp, cell) in cases {
        let tables = read_tables("WPSIO_COMPLEX_SAMPLES", file);
        assert_eq!(tables.len(), 1);
        let table = &tables[0];
        assert_eq!(table.cp, cp);
        assert_eq!(table.cell_at(text_cp), Some(cell));
        let runs = table.direct_placement_runs();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].rows, 0..1);
        let Placement::Floating(position) = &runs[0].placement else {
            panic!("existing binary Word floating table");
        };
        assert_eq!(position.vertical.relative_from, reference);
        assert_eq!(position.vertical.offset, offset);
        assert_eq!(table.rows[0].properties.floating_position().as_ref(), Some(position));
    }
}
