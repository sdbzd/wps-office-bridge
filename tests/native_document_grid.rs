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
