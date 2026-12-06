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
