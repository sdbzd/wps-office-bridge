//! Opt-in real regression from the National Development and Reform Commission.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use wpsio::{WriterSource, WpsDocument};

#[test]
#[ignore = "requires the verified public NDRC sample in WPSIO_LARGE_NATIVE_WPS"]
fn official_147_page_wps_is_read_and_exported_byte_for_byte() {
    let path = std::env::var_os("WPSIO_LARGE_NATIVE_WPS").expect("set WPSIO_LARGE_NATIVE_WPS");
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(bytes.len(), 47_132_160);
    let WriterSource::Binary(source) = WriterSource::from_bytes(&bytes).unwrap() else {
        panic!("expected a binary Writer source");
    };
    let doc = source.document();
    assert_eq!(doc.fib.ccp_text, 83_452);
    assert!(doc.text.contains("加强水利基础设施建设"));
    assert_eq!(doc.read_binary_page_sections().unwrap().len(), 17);
    let tables = doc.table_structure().unwrap();
    assert_eq!(tables.len(), 20);
    assert_eq!(tables.iter().map(|table| table.rows.len()).sum::<usize>(), 160);
    let tocs = doc.read_binary_cached_tocs().unwrap();
    assert_eq!(tocs.len(), 1);
    let toc = &tocs[0];
    let paragraphs: Vec<_> = toc.paragraphs.iter().filter(|p| !p.text.trim().is_empty()).collect();
    assert_eq!(paragraphs.len(), 84);
    assert_eq!(paragraphs[0].text, "第一篇  开启全面建设社会主义现代化国家新征程\t1");
    assert_eq!(paragraphs[83].text.trim(), "第六十五章  完善规划实施机制\t140");
    assert!(paragraphs.iter().all(|p| {
        let Some((title, number)) = p.text.trim().rsplit_once('\t') else {
            return false;
        };
        !title.is_empty()
            && number.parse::<u32>().is_ok()
            && !title.contains("HYPERLINK")
            && !title.contains("PAGEREF")
    }));
    let utf16: Vec<_> = doc.text.encode_utf16().collect();
    for p in paragraphs {
        assert!(p.spans.iter().all(|r| toc.field.start < r.start && r.end < toc.field.end));
        let decoded = p.spans.iter().flat_map(|r| utf16[r.start as usize..r.end as usize].iter().copied()).collect::<Vec<_>>();
        assert_eq!(String::from_utf16(&decoded).unwrap(), p.text);
        if let Some(cp) = p.mark_cp {
            assert_eq!(utf16[cp as usize], 13);
        }
    }
    assert_eq!(source.to_bytes().unwrap().as_ref(), bytes);
    assert_eq!(WpsDocument::open(path).unwrap().text, doc.text);
}

#[test]
#[ignore = "requires the verified public NDRC sample in WPSIO_LARGE_NATIVE_WPS"]
fn official_indicator_table_preserves_external_rows_and_cell_padding() {
    let path = std::env::var_os("WPSIO_LARGE_NATIVE_WPS").expect("set WPSIO_LARGE_NATIVE_WPS");
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(bytes.len(), 47_132_160);
    let WriterSource::Binary(source) = WriterSource::from_bytes(&bytes).unwrap() else {
        panic!("expected a binary Writer source");
    };
    let doc = source.document();
    let tables = doc.table_structure().unwrap();
    let table = tables.iter().find(|table| table.cp == (11_780..12_598)).unwrap();
    assert_eq!(table.depth, 1);
    assert_eq!(table.grid_edges, [-8, 669, 5042, 5982, 6902, 8012, 8706]);
    assert_eq!(table.rows.len(), 22);
    assert_eq!(table.rows[0].cells.len(), 1);
    assert_eq!(table.rows[0].cells[0].column_span, 6);
    assert!(table.rows[1..].iter().all(|row| row.cells.len() == 6));
    assert_eq!(table.rows.iter().map(|row| row.cells.len()).sum::<usize>(), 127);

    let formatting = doc.formatting().unwrap();
    let text: Vec<_> = doc.text.encode_utf16().collect();
    for (index, row) in table.rows.iter().enumerate() {
        let cp = row.cp.end - 1;
        assert_eq!(text[cp as usize], 7);
        assert_eq!(row.cells.last().unwrap().mark + 1, cp);
        let record = &formatting.paragraphs.iter().find(|p| p.cp.contains(&cp)).unwrap().record;
        if index == 0 {
            assert_eq!(record.papx.as_slice(), doc.paragraph_properties(record).unwrap().as_ref());
        } else {
            // External paragraph format, not a missing row. The Data record holds the TTP and grid.
            assert_eq!(record.papx.len(), 6);
            assert_eq!(&record.papx[..2], &[0x46, 0x66]);
            let resolved = doc.paragraph_properties(record).unwrap();
            assert!(resolved.len() > record.papx.len());
            assert!(row.properties.modifiers.iter().any(|entry| entry.opcode == 0x2417 && entry.operand == [1]));
        }

        let row_geometry = row.geometry();
        for (cell, geometry) in row_geometry.cells.iter().enumerate() {
            assert_eq!(geometry.margins.left, 0);
            let expected_right = if index == 17 && (1..=3).contains(&cell) { 40 } else { 0 };
            assert_eq!(geometry.margins.right, expected_right, "row {index}, cell {cell}");
        }
    }
    let label = &table.rows[1].cells[0].text;
    assert_eq!(String::from_utf16(&text[label.start as usize..label.end as usize]).unwrap(), "类别");
    let control = &tables.iter().find(|table| table.cp == (13_480..14_159)).unwrap().rows[0];
    let default = control.geometry().cells[0].margins;
    assert_eq!((default.left, default.right), (108, 108));
    assert_eq!(source.to_bytes().unwrap().as_ref(), bytes);
}

#[test]
#[ignore = "requires the verified public NDRC sample in WPSIO_LARGE_NATIVE_WPS"]
fn official_indicator_table_resolves_single_spacing_over_fixed_style() {
    use wpsio::BinaryLineSpacing;

    let path = std::env::var_os("WPSIO_LARGE_NATIVE_WPS").expect("set WPSIO_LARGE_NATIVE_WPS");
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(bytes.len(), 47_132_160);
    let WriterSource::Binary(source) = WriterSource::from_bytes(&bytes).unwrap() else {
        panic!("expected a binary Writer source");
    };
    let doc = source.document();
    let tables = doc.table_structure().unwrap();
    let table = tables.iter().find(|table| table.cp == (11_780..12_598)).unwrap();
    let formatting = doc.formatting().unwrap();
    let text: Vec<_> = doc.text.encode_utf16().collect();
    // These labels contain two native paragraphs, unlike the wrapped body cells.
    for (row, cell, paragraphs) in [(2, 0, 2), (5, 0, 2), (8, 0, 2), (15, 0, 2), (20, 0, 2),
                                    (2, 4, 1), (3, 4, 1), (5, 4, 1), (8, 4, 1)] {
        let cp = &table.rows[row].cells[cell].text;
        let units = &text[cp.start as usize..cp.end as usize];
        assert_eq!(units.iter().filter(|&&unit| unit == 13).count() + 1, paragraphs);
        assert!(units.iter().all(|&unit| unit != 11), "row {row}, cell {cell}");
        let spans: Vec<_> = formatting.paragraphs.iter()
            .filter(|entry| entry.cp.end > cp.start && entry.cp.start < cp.end).collect();
        assert_eq!(spans.len(), paragraphs, "row {row}, cell {cell}");
        for span in spans {
            let effective = formatting.resolve_at(doc, span.cp.start.max(cp.start)).unwrap();
            let operands: Vec<_> = effective.paragraph.iter().filter(|op| op.opcode == 0x6412)
                .map(|op| op.operand.as_slice()).collect();
            // Inherited fixed 588 twips is overridden by direct single spacing.
            assert_eq!(operands, [&[0xb4, 0xfd, 0, 0][..], &[0xf0, 0, 1, 0][..]]);
            assert_eq!(effective.line_spacing().unwrap(), Some(BinaryLineSpacing::Multiple(240)));
            assert_eq!(effective.paragraph_grid_override().unwrap(), Some(false));
        }
    }
    assert_eq!(source.to_bytes().unwrap().as_ref(), bytes);
}
