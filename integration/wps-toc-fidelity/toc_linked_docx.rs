//! Opt-in native-only DOCX export probe. The caller verifies fixture
//! provenance and never uses this temporary model for native re-saving.
fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    assert_eq!(args.len(), 3, "usage: toc_linked_docx <verified native WPS> <output.docx>");
    let bytes = std::fs::read(&args[1]).expect("read native WPS input");
    let doc = craft_doc_binary::read_native_wps_for_docx_export(&bytes).expect("import native WPS");
    let output = craft_docx::write(&doc).expect("write DOCX");
    std::fs::write(&args[2], output).expect("save candidate");
}
