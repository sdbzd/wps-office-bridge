//! Round-trip edits to direct table width and cell padding in genuine WPS files.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{env, fs, path::Path};
use wpsio::{CellMargins, PreferredWidth, WriterSource};

#[test]
#[ignore = "requires hbut-01.wps and yantai-04.wps in WPSIO_NATIVE_SAMPLES"]
fn native_direct_table_geometry_edits_touch_only_target_bytes() {
    let directory = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    let input = fs::read(Path::new(&directory).join("hbut-01.wps")).unwrap();
    let WriterSource::Binary(mut writer) = WriterSource::from_bytes(&input).unwrap() else {
        panic!("not a binary WPS file");
    };
    let original = writer.document().table_structure().unwrap();
    let row = &original[0].rows[0];
    let cp = row.cp.end - 1;

    // An absent selector and an invalid unit must leave the original image intact.
    assert!(
        writer
            .replace_table_row_operand(cp, 0xd635, &[5, 0, 2, 3, 20, 2])
            .is_err()
    );
    assert!(
        writer
            .replace_table_row_operand(cp, 0xd632, &[6, 0, 1, 1, 2, 58, 0])
            .is_err()
    );
    assert_eq!(writer.to_bytes().unwrap().as_ref(), input);

    writer
        .replace_table_row_operand(cp, 0xd632, &[6, 0, 1, 1, 3, 58, 0])
        .unwrap();
    writer
        .replace_table_row_operand(cp, 0xd635, &[5, 0, 1, 3, 20, 2])
        .unwrap();
    writer
        .replace_table_row_operand(cp, 0xf614, &[3, 14, 35])
        .unwrap();
    let output = writer.to_bytes().unwrap();
    assert_eq!(output.len(), input.len());
    assert_eq!(output.iter().zip(&input).filter(|(a, b)| a != b).count(), 3);
    let WriterSource::Binary(reopened) = WriterSource::from_bytes(&output).unwrap() else {
        panic!("format changed");
    };
    let updated = reopened.document().table_structure().unwrap();
    let expected = row.geometry();
    let geometry = updated[0].rows[0].geometry();
    assert_eq!(
        geometry.preferred_table_width,
        Some(PreferredWidth::Twips(8974))
    );
    assert_eq!(
        geometry.cells[0].preferred_width,
        Some(PreferredWidth::Twips(532))
    );
    assert_eq!(
        geometry.cells[0].margins,
        CellMargins {
            top: 58,
            ..expected.cells[0].margins
        }
    );
    assert_eq!(&geometry.cells[1..], &expected.cells[1..]);
    assert_eq!(updated[0].rows[0].cells, row.cells);
    assert_eq!(&updated[0].rows[1..], &original[0].rows[1..]);
    assert_eq!(reopened.document().text, writer.document().text);

    let input = fs::read(Path::new(&directory).join("yantai-04.wps")).unwrap();
    let WriterSource::Binary(mut writer) = WriterSource::from_bytes(&input).unwrap() else {
        panic!("not a binary WPS file");
    };
    let table = writer.document().table_structure().unwrap();
    let cp = table[0].rows[0].cp.end - 1;
    writer
        .replace_table_row_operand(cp, 0xd634, &[6, 0, 1, 2, 3, 109, 0])
        .unwrap();
    let output = writer.to_bytes().unwrap();
    assert_eq!(output.len(), input.len());
    assert_eq!(output.iter().zip(&input).filter(|(a, b)| a != b).count(), 1);
    let WriterSource::Binary(reopened) = WriterSource::from_bytes(&output).unwrap() else {
        panic!("format changed");
    };
    let updated = reopened.document().table_structure().unwrap();
    assert_eq!(
        updated[0].rows[0].properties.floating_position(),
        table[0].rows[0].properties.floating_position()
    );
    assert!(
        updated[0].rows[0]
            .geometry()
            .cells
            .iter()
            .all(|cell| cell.margins.left == 109 && cell.margins.right == 108)
    );
}
