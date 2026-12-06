//! Opt-in document grid checks for the native Kingsoft WPS corpus.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{env, fs, path::Path};
use wpsio::WriterSource;
use wpsio::layout::BinaryGridMode;

#[test]
#[ignore = "requires the native WPS files in tests/native_wps_samples.tsv"]
fn native_grid_pitch_is_updated_in_place() {
    let root = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    let mut edited = 0;
    for entry in include_str!("native_wps_samples.tsv").lines() {
        let (name, _) = entry.split_once('\t').unwrap();
        let bytes = fs::read(Path::new(&root).join(name)).unwrap();
        let WriterSource::Binary(mut writer) = WriterSource::from_bytes(&bytes).unwrap() else {
            panic!("{name}: expected a native binary WPS file");
        };
        let sections = writer.document().layout_sections().unwrap();
        for (index, section) in sections.iter().enumerate() {
            let grid = section
                .document_grid()
                .unwrap_or_else(|error| panic!("{name} section {index}: {error}"));
            if grid.mode == BinaryGridMode::Disabled {
                continue;
            }
            let Some(previous) = grid.line_pitch_twips else {
                continue;
            };
            let next = if previous == 360 { 361 } else { 360 };
            let before = writer.to_bytes().unwrap().into_owned();
            writer.set_section_grid_line_pitch(index, next).unwrap();
            let after = writer.to_bytes().unwrap();
            assert_eq!(before.len(), after.len());
            assert!(after.as_ref() != before.as_slice());
            assert!(
                before
                    .iter()
                    .zip(after.iter())
                    .filter(|(x, y)| x != y)
                    .count()
                    <= 2
            );
            let WriterSource::Binary(reopened) = WriterSource::from_bytes(&after).unwrap() else {
                panic!("{name}: edited file is not binary Writer");
            };
            let updated = reopened.document().layout_sections().unwrap();
            let actual = updated[index].document_grid().unwrap();
            assert_eq!(actual.line_pitch_twips, Some(next));
            assert_eq!(actual.mode, grid.mode);
            assert_eq!(actual.character_pitch_delta, grid.character_pitch_delta);
            edited += 1;
        }
    }
    assert!(
        edited > 0,
        "the native corpus must exercise an active document grid"
    );
}

#[test]
#[ignore = "requires hbut-01.wps in WPSIO_NATIVE_SAMPLES"]
fn native_grid_honors_the_table_line_height_compatibility_bit() {
    use wpsio::{WpsDocument, container::Container};

    let root = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    let original = fs::read(Path::new(&root).join("hbut-01.wps")).unwrap();
    let doc = WpsDocument::from_bytes(&original).unwrap();
    let grid = doc.layout_sections().unwrap()[0].document_grid().unwrap();
    assert_eq!(grid.mode, BinaryGridMode::CharactersAndLines);
    assert_eq!(grid.line_pitch_twips, Some(579));
    assert_eq!(grid.character_pitch_delta, Some(-849));
    assert!(!doc.table_structure().unwrap().is_empty());
    let pitch = 579 * wpsio::page_layout::EMU_PER_TWIP;
    let measured = pitch - 1;

    assert_eq!(
        doc
            .snap_binary_grid_line_height_emu(0, measured, true, true)
            .unwrap(),
        Some(pitch)
    );
    assert_eq!(
        doc
            .snap_binary_grid_line_height_emu(0, measured, false, true)
            .unwrap(),
        Some(measured)
    );

    // Keep the native grid, section geometry and table; toggle only bit D
    // of Copts in a test copy to exercise the opposite compatibility setting.
    let word = doc.container.require("WordDocument").unwrap();
    let fc_dop = doc.fib.rg_fc_lcb_offset + 31 * 8;
    let dop_at = u32::from_le_bytes(word[fc_dop..fc_dop + 4].try_into().unwrap()) as usize;
    assert_eq!(doc.table_block(31).unwrap().unwrap()[512] & 8, 0);
    let mut table = doc.table.bytes().to_vec();
    table[dop_at + 512] |= 8;
    let mut patch = Container { streams: Vec::new() };
    patch.set(&doc.table_name, table);
    let mut variant = original.clone();
    patch.apply_in_place(&mut variant).unwrap();
    assert_eq!(
        original.iter().zip(&variant).filter(|(a, b)| a != b).count(),
        1
    );
    let variant = WpsDocument::from_bytes(&variant).unwrap();
    assert_eq!(variant.text, doc.text);
    assert_eq!(
        variant.layout_sections().unwrap(),
        doc.layout_sections().unwrap()
    );
    assert_eq!(
        variant.table_structure().unwrap(),
        doc.table_structure().unwrap()
    );
    assert_eq!(
        variant
            .snap_binary_grid_line_height_emu(0, measured, true, false)
            .unwrap(),
        Some(pitch)
    );
    assert_eq!(
        variant
            .snap_binary_grid_line_height_emu(0, measured, true, true)
            .unwrap(),
        Some(measured)
    );
    assert!(
        variant
            .snap_binary_grid_line_height_emu(usize::MAX, measured, true, true)
            .is_err()
    );
}

#[test]
#[ignore = "requires the pinned native Huangshi WPS sample"]
fn native_huangshi_line_grid_is_not_an_explicit_paragraph_opt_out() {
    let root = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    let bytes = fs::read(Path::new(&root).join("huangshi-grid.wps")).unwrap();
    let WriterSource::Binary(source) = WriterSource::from_bytes(&bytes).unwrap() else {
        panic!("expected the native binary sample");
    };
    let document = source.document();
    let sections = document.layout_sections().unwrap();
    assert_eq!(sections.len(), 1);
    let grid = sections[0].document_grid().unwrap();
    assert_eq!(grid.mode, BinaryGridMode::LinesOnly);
    assert_eq!(grid.line_pitch_twips, Some(312));
    assert_eq!(grid.character_pitch_delta, Some(0));
    assert_eq!(document.fib.ccp_text, 3713);
    let formatting = document.formatting().unwrap();
    for cp in 0..document.fib.ccp_text {
        let layers = formatting.resolve_at(document, cp).unwrap();
        assert_eq!(layers.paragraph_grid_override().unwrap(), None, "CP {cp}");
        assert!(!layers.character.iter().any(|op| op.opcode == 0x0868), "CP {cp}");
    }
    // External measurement yields 23.17pt without the grid. Applying the
    // stored active vertical grid yields two pitches, 31.20pt, not 15.60pt.
    let measured = 294_259; // 23.17pt * 12,700 EMU/pt
    assert_eq!(
        document.snap_binary_grid_line_height_emu(0, measured, true, false).unwrap(),
        Some(396_240)
    );
    assert_eq!(
        document.snap_binary_grid_line_height_emu(0, measured, false, false).unwrap(),
        Some(measured)
    );
    assert_eq!(source.to_bytes().unwrap().as_ref(), bytes);
}

#[test]
fn binary_paragraph_grid_override_preserves_absence_and_rejects_invalid_bool8() {
    let mut formatting = wpsio::BinaryFormatting {
        paragraph_style: 0,
        character_style: None,
        paragraph: Vec::new(),
        character: vec![wpsio::Sprm { opcode: 0x0868, operand: vec![0] }],
    };
    assert_eq!(formatting.paragraph_grid_override().unwrap(), None);
    formatting.paragraph.push(wpsio::Sprm { opcode: 0x2447, operand: vec![1] });
    assert_eq!(formatting.paragraph_grid_override().unwrap(), Some(true));
    formatting.paragraph.push(wpsio::Sprm { opcode: 0x2447, operand: vec![0] });
    assert_eq!(formatting.paragraph_grid_override().unwrap(), Some(false));
    for value in [vec![0x81], vec![2], vec![], vec![1, 0]] {
        formatting.paragraph.last_mut().unwrap().operand = value;
        assert!(formatting.paragraph_grid_override().is_err());
    }
}
