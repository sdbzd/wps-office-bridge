//! Round-trip edits to direct table width and cell padding in genuine WPS files.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{env, fs, path::Path};
use wpsio::{BinaryWriter, CellMargins, PreferredWidth, WriterSource, container::locate_stream};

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

#[test]
#[ignore = "requires yantai-04.wps in WPSIO_NATIVE_SAMPLES"]
fn native_text_and_external_table_edits_compose_and_revert_byte_exactly() {
    let directory = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    let original = fs::read(Path::new(&directory).join("yantai-04.wps")).unwrap();
    let mut text_first = binary(&original);
    let mut padding_first = binary(&original);
    let tables = text_first.document().table_structure().unwrap();
    let row = &tables[0].rows[0];
    let row_cp = row.cp.end - 1;
    let original_glyph = '基';
    let replacement_glyph = '测';
    assert!(text_first.document().text.starts_with(original_glyph));
    assert!(
        row.geometry()
            .cells
            .iter()
            .all(|cell| cell.margins.left == 108)
    );

    text_first.replace_text_range(0..1, "测").unwrap();
    let text_only = text_first.to_bytes().unwrap().into_owned();
    padding_first
        .replace_table_row_operand(row_cp, 0xd634, &[6, 0, 1, 2, 3, 109, 0])
        .unwrap();
    let padding_only = padding_first.to_bytes().unwrap().into_owned();

    // A rejected edit must leave both the file image and parsed state intact.
    assert!(
        text_first
            .replace_table_row_operand(row_cp, 0xd634, &[6, 0, 1, 2, 2, 109, 0])
            .is_err()
    );
    assert!(padding_first.replace_text_range(0..1, "\r").is_err());
    assert_eq!(text_first.to_bytes().unwrap().as_ref(), text_only);
    assert_eq!(padding_first.to_bytes().unwrap().as_ref(), padding_only);

    text_first
        .replace_table_row_operand(row_cp, 0xd634, &[6, 0, 1, 2, 3, 109, 0])
        .unwrap();
    padding_first.replace_text_range(0..1, "测").unwrap();
    let both = text_first.to_bytes().unwrap();
    assert_eq!(padding_first.to_bytes().unwrap(), both);

    // Prove that edits affect only their own physical CFB stream bytes.
    let text_changes = byte_diffs(&original, &text_only);
    let padding_changes = byte_diffs(&original, &padding_only);
    assert_eq!(text_changes.len(), 2);
    assert_in_stream(&original, "WordDocument", &text_changes);
    assert_eq!(padding_changes.len(), 1);
    assert_in_stream(&original, "Data", &padding_changes);
    let mut expected = text_only.clone();
    for &offset in &padding_changes {
        expected[offset] = padding_only[offset];
    }
    assert_eq!(byte_diffs(&expected, &both), Vec::<usize>::new());

    let mut undo_text_first = binary(&both);
    let mut undo_padding_first = binary(&both);
    let original_text = binary(&original).document().text.clone();
    let mut expected_text = String::from(replacement_glyph);
    expected_text.push_str(original_text.strip_prefix(original_glyph).unwrap());
    assert_eq!(undo_text_first.document().text, expected_text);
    let mut expected_geometry = row.geometry();
    for cell in &mut expected_geometry.cells {
        cell.margins.left = 109;
    }
    let changed = undo_text_first.document().table_structure().unwrap();
    assert_eq!(changed[0].rows[0].geometry(), expected_geometry);
    assert_eq!(changed[0].rows[0].cells, row.cells);
    assert_eq!(&changed[0].rows[1..], &tables[0].rows[1..]);
    assert_eq!(&changed[1..], &tables[1..]);

    undo_text_first.replace_text_range(0..1, "基").unwrap();
    assert_eq!(undo_text_first.to_bytes().unwrap().as_ref(), padding_only);
    undo_text_first
        .replace_table_row_operand(row_cp, 0xd634, &[6, 0, 1, 2, 3, 108, 0])
        .unwrap();
    assert_eq!(undo_text_first.to_bytes().unwrap().as_ref(), original);

    undo_padding_first
        .replace_table_row_operand(row_cp, 0xd634, &[6, 0, 1, 2, 3, 108, 0])
        .unwrap();
    assert_eq!(undo_padding_first.to_bytes().unwrap().as_ref(), text_only);
    undo_padding_first.replace_text_range(0..1, "基").unwrap();
    assert_eq!(undo_padding_first.to_bytes().unwrap().as_ref(), original);
}

fn binary(bytes: &[u8]) -> Box<BinaryWriter<'_>> {
    let WriterSource::Binary(writer) = WriterSource::from_bytes(bytes).unwrap() else {
        panic!("not a binary WPS file");
    };
    writer
}

fn byte_diffs(original: &[u8], edited: &[u8]) -> Vec<usize> {
    assert_eq!(original.len(), edited.len());
    original
        .iter()
        .zip(edited)
        .enumerate()
        .filter_map(|(offset, (old, new))| (old != new).then_some(offset))
        .collect()
}

// locate_stream returns sector starts, not individual byte positions.
fn assert_in_stream(image: &[u8], name: &str, changes: &[usize]) {
    let mut file = cfb::CompoundFile::open(std::io::Cursor::new(image)).unwrap();
    let stream_len = usize::try_from(file.open_stream(name).unwrap().len()).unwrap();
    let mini_cutoff = u32::from_le_bytes(image[56..60].try_into().unwrap()) as usize;
    let shift_at = if stream_len < mini_cutoff { 32 } else { 30 };
    let shift = u16::from_le_bytes(image[shift_at..shift_at + 2].try_into().unwrap());
    let sector_size = 1_usize << shift;
    let sectors = locate_stream(image, name).unwrap();
    for &offset in changes {
        assert!(
            sectors.iter().enumerate().any(|(index, &start)| {
                let size = stream_len.saturating_sub(index * sector_size).min(sector_size);
                (start..start + size).contains(&offset)
            }),
            "byte {offset} lies outside {name}"
        );
    }
}

#[test]
#[ignore = "requires hbut-01.wps and guangan-03.wps in WPSIO_NATIVE_SAMPLES"]
fn native_cell_vertical_alignment_is_read_and_reversible() {
    use wpsio::BinaryCellVerticalAlignment::{Bottom, Center, Top};

    let directory = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    let input = fs::read(Path::new(&directory).join("hbut-01.wps")).unwrap();
    let mut writer = binary(&input);
    let before = writer.document().table_structure().unwrap();
    let row = &before[0].rows[0];
    let cp = row.cp.end - 1;
    assert_eq!(row.direct_cell_vertical_alignment(0), Some(Center));
    assert_eq!(
        before[4].rows[1].direct_cell_vertical_alignment(0),
        Some(Bottom)
    );
    let other_input = fs::read(Path::new(&directory).join("guangan-03.wps")).unwrap();
    let other = binary(&other_input);
    assert_eq!(
        other.document().table_structure().unwrap()[0].rows[2]
            .direct_cell_vertical_alignment(4),
        Some(Top)
    );

    assert!(
        writer
            .set_binary_cell_vertical_alignment(cp, row.cells.len(), Bottom)
            .is_err()
    );
    assert!(
        writer
            .set_binary_cell_vertical_alignment(cp - 1, 0, Bottom)
            .is_err()
    );
    assert_eq!(writer.to_bytes().unwrap().as_ref(), input);
    writer
        .set_binary_cell_vertical_alignment(cp, 0, Bottom)
        .unwrap();
    let changed = writer.to_bytes().unwrap();
    let mut bits = byte_diffs(&input, &changed)
        .into_iter()
        .map(|i| input[i] ^ changed[i])
        .collect::<Vec<_>>();
    bits.sort_unstable();
    assert_eq!(bits, [1, 0x80]);

    let mut reopened = binary(&changed);
    let after = reopened.document().table_structure().unwrap();
    let new_row = &after[0].rows[0];
    assert_eq!(new_row.direct_cell_vertical_alignment(0), Some(Bottom));
    assert_eq!(
        new_row.direct_cell_vertical_alignment(1),
        row.direct_cell_vertical_alignment(1)
    );
    let mut first_cell = row.cells[0].clone();
    first_cell.flags = first_cell.flags.map(|bits| (bits & !0x0180) | 0x0100);
    assert_eq!(new_row.cells[0], first_cell);
    assert_eq!(new_row.cells[1..], row.cells[1..]);
    assert_eq!(new_row.geometry(), row.geometry());
    assert_eq!(&after[0].rows[1..], &before[0].rows[1..]);
    assert_eq!(&after[1..], &before[1..]);
    assert_eq!(reopened.document().text, writer.document().text);
    reopened
        .set_binary_cell_vertical_alignment(cp, 0, Center)
        .unwrap();
    assert_eq!(reopened.to_bytes().unwrap().as_ref(), input);
}


#[test]
#[ignore = "requires hbut-01.wps in WPSIO_NATIVE_SAMPLES"]
fn native_cell_range_alignment_overrides_only_selected_cells() {
    use wpsio::{BinaryCellVerticalAlignment::{Bottom, Center, Top}, Sprm};

    let directory = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    let input = fs::read(Path::new(&directory).join("hbut-01.wps")).unwrap();
    let writer = binary(&input);
    let mut row = writer.document().table_structure().unwrap()[0].rows[0].clone();
    let original_second = row.direct_cell_vertical_alignment(1);
    assert_eq!(row.direct_cell_vertical_alignment(0), Some(Center));
    for operand in [[3, 0, 1, 2], [3, 1, 2, 0], [3, 1, 0, 2], [3, 0, 255, 0]] {
        row.properties.modifiers.push(Sprm { opcode: 0xd62c, operand: operand.to_vec() });
    }
    assert_eq!(row.direct_cell_vertical_alignment(0), Some(Bottom));
    assert_eq!(row.direct_cell_vertical_alignment(1), Some(Top));
    assert_eq!(row.direct_cell_vertical_alignment(row.cells.len()), None);
    row.properties.modifiers.retain(|op| op.opcode != 0xd62c);
    assert_eq!(row.direct_cell_vertical_alignment(1), original_second);
}

#[test]
#[ignore = "requires hbut-01.wps, yantai-04.wps and guangan-02.wps in WPSIO_NATIVE_SAMPLES"]
fn native_modern_table_borders_distinguish_color_and_explicit_no_border() {
    use wpsio::{BinaryBorderColor, BinaryTableBorder};

    let root = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    for (name, color, width, line_type) in [
        ("hbut-01.wps", BinaryBorderColor::Automatic, 4, 1),
        ("yantai-04.wps", BinaryBorderColor::Rgb([0, 0, 0]), 4, 1),
        ("guangan-02.wps", BinaryBorderColor::Automatic, 0, 0),
    ] {
        let input = fs::read(Path::new(&root).join(name)).unwrap();
        let writer = binary(&input);
        let tables = writer.document().table_structure().unwrap();
        let row = &tables[0].rows[0];
        let borders = row.properties.direct_modern_borders().unwrap().unwrap();
        let expected = BinaryTableBorder::Specified {
            color,
            line_type,
            raw_width: width,
            spacing_points: 0,
            shadow: false,
            frame: false,
        };
        assert_eq!(borders.top, expected, "{name}");
        assert_eq!(borders.right, expected, "{name}");
        if name == "yantai-04.wps" {
            let cell = row.direct_modern_cell_border_overrides(0).unwrap();
            assert_eq!(cell.diagonal_down, Some(BinaryTableBorder::Nil));
        } else {
            assert_eq!(
                row.direct_modern_cell_border_overrides(0).unwrap().diagonal_down,
                None
            );
        }
        assert_eq!(writer.to_bytes().unwrap().as_ref(), input);
    }
}
