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
    assert_eq!(source.to_bytes().unwrap().as_ref(), bytes);
    assert_eq!(WpsDocument::open(path).unwrap().text, doc.text);
}
