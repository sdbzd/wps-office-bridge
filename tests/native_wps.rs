//! Opt-in tests of genuine Kingsoft WPS Writer files from public sources.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{env, fs, path::Path};
use wpsio::{CellMargins, PreferredWidth, RowHeight, WriterSource};

#[test]
#[ignore = "requires the native WPS files in tests/native_wps_samples.tsv"]
fn public_native_wps_layout_and_round_trip() {
    let dir = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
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
        let tables = doc.table_structure().unwrap();
        let sections = doc.read_binary_page_sections().unwrap();
        let headers = doc.section_headers().unwrap();
        let breaks = doc.read_binary_flow_breaks().unwrap();
        let anchors = doc.read_binary_floating_anchors().unwrap();
        assert_eq!(sections.len(), headers.len(), "{name}");
        doc.formatting()
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        for row in tables.iter().flat_map(|table| &table.rows) {
            assert_eq!(row.geometry().cells.len(), row.cells.len(), "{name}");
        }

        match name {
            "hbut-01.wps" => {
                assert_eq!(tables.len(), 6);
                assert_eq!(breaks.len(), 6);
                let row = &tables[0].rows[0];
                assert_eq!(row.cells[0].row_span, 11);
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
            }
            "yantai-04.wps" => {
                let row = &tables[0].rows[0];
                assert!(row.properties.floating_position().is_some());
                assert_eq!(row.geometry().height, RowHeight::Exact(599));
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
            _ => {}
        }
    }
}
