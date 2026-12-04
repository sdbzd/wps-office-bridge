//! Validate note numbering options against native WPS files.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{env, path::Path};
use wpsio::{BinaryNoteRestart, WpsDocument};

#[test]
#[ignore = "requires the native WPS files in tests/native_wps_samples.tsv"]
fn native_note_settings_follow_document_versions() {
    let dir = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    for line in include_str!("native_wps_samples.tsv").lines() {
        let (name, _) = line.split_once('\t').unwrap();
        let document = WpsDocument::open(Path::new(&dir).join(name)).unwrap();
        assert!(
            document
                .read_binary_legacy_note_numbering()
                .unwrap_or_else(|error| panic!("{name}: {error}"))
                .is_none(),
            "{name}: the extended WPS FIB selects section numbering"
        );
        for section in document.layout_sections().unwrap() {
            section
                .note_numbering_settings()
                .unwrap_or_else(|error| panic!("{name}: {error}"));
        }
    }

    // Exercise the compatibility branch by adapting the FIB and DOP in a
    // disposable copy of a real WPS container.
    let original = WpsDocument::open(Path::new(&dir).join("ujs-paper.wps")).unwrap();
    let mut container = original.container.clone();
    let mut word = container.require("WordDocument").unwrap().to_vec();
    let at = original.fib.rg_fc_lcb_offset + usize::from(original.fib.cb_rg_fc_lcb) * 8;
    word[2..4].copy_from_slice(&0xC1u16.to_le_bytes());
    word[at..at + 2].fill(0);
    let dop_index = original.fib.rg_fc_lcb_offset + 31 * 8;
    let dop_at = u32::from_le_bytes(word[dop_index..dop_index + 4].try_into().unwrap()) as usize;
    let table_name = original.fib.table_stream_name();
    let mut table = container.require(table_name).unwrap().to_vec();
    let dop = &mut table[dop_at..dop_at + 496];
    dop[2..4].copy_from_slice(&(6u16 << 2 | 2).to_le_bytes());
    dop[52..54].copy_from_slice(&(1u16 << 2 | 1).to_le_bytes());
    dop[492..494].copy_from_slice(&1u16.to_le_bytes());
    dop[494..496].copy_from_slice(&2u16.to_le_bytes());
    container.set("WordDocument", word);
    container.set(table_name, table);
    let adapted = WpsDocument::from_container(container).unwrap();
    let settings = adapted
        .read_binary_legacy_note_numbering()
        .unwrap()
        .unwrap();
    assert_eq!(settings.footnote.restart, BinaryNoteRestart::EachPage);
    assert_eq!(settings.footnote.label(2).as_deref(), Some("VII"));
    assert_eq!(settings.endnote.restart, BinaryNoteRestart::EachSection);
    assert_eq!(settings.endnote.label(2).as_deref(), Some("ii"));
}
