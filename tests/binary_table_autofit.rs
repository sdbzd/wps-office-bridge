//! Binary table auto-fit decoding and real-source width independence.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use wpsio::{BinaryTableAutoFit as Fit, PreferredWidth, Sprm, TableRowProperties, WriterSource};

fn sprm(opcode: u16, operand: &[u8]) -> Sprm {
    Sprm { opcode, operand: operand.to_vec() }
}

fn row(modifiers: Vec<Sprm>) -> TableRowProperties {
    TableRowProperties {
        depth: 1,
        column_boundaries: Some(vec![0, 1_000, 2_000]),
        repeat_header: None,
        cannot_split: None,
        height: None,
        modifiers,
    }
}

#[test]
fn direct_settings_are_distinct_and_last_operand_wins() {
    let width = sprm(0xf614, &[3, 0xd0, 7]);
    let style = sprm(0x563a, &[0x0b, 0]);
    let cases = [
        (vec![], Fit::Unspecified),
        (vec![vec![0]], Fit::Fixed),
        (vec![vec![1]], Fit::FitContents),
        (vec![vec![1], vec![0]], Fit::Fixed),
        (vec![vec![0], vec![1]], Fit::FitContents),
        (vec![vec![1], vec![2]], Fit::Invalid),
        (vec![vec![1], vec![]], Fit::Invalid),
        (vec![vec![0, 1]], Fit::Invalid),
    ];
    for (values, expected) in cases {
        let mut ops = vec![width.clone(), style.clone()];
        ops.extend(values.iter().map(|bytes| sprm(0x3615, bytes)));
        let parsed = row(ops);
        assert_eq!(parsed.direct_auto_fit(), expected);
        assert_eq!(parsed.column_boundaries, Some(vec![0, 1_000, 2_000]));
    }
}

fn load(path: &std::path::Path) -> Vec<wpsio::BinaryTable> {
    let bytes = std::fs::read(path).unwrap();
    let WriterSource::Binary(source) = WriterSource::from_bytes(&bytes).unwrap() else {
        panic!("expected native binary");
    };
    assert_eq!(source.to_bytes().unwrap().as_ref(), bytes);
    source.document().table_structure().unwrap()
}

#[test]
#[ignore = "requires the native hbut files in WPSIO_NATIVE_SAMPLES"]
fn genuine_native_rows_distinguish_explicit_auto_fit_from_width() {
    let data = std::env::var_os("WPSIO_NATIVE_SAMPLES").expect("native fixture folder");
    let root = std::path::Path::new(&data);
    let tables = load(&root.join("hbut-01.wps"));
    let selected = tables.iter().find(|t| t.cp == (3309..3515)).unwrap();
    assert_eq!(selected.rows.len(), 2);
    assert!(selected.rows.iter().all(|r| {
        r.properties.direct_auto_fit() == Fit::FitContents
            && r.geometry().preferred_table_width == Some(PreferredWidth::Auto)
    }));
    let tables = load(&root.join("hbut-02.wps"));
    assert_eq!(tables[0].rows.len(), 9);
    assert!(tables[0].rows.iter().all(|r| r.properties.direct_auto_fit() == Fit::Unspecified));
    assert!(tables[0].rows.iter().any(|r| {
        matches!(r.geometry().preferred_table_width, Some(PreferredWidth::Twips(_)))
    }));
}
