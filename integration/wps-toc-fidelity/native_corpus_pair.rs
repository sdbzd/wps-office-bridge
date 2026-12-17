//! Test-only paired conversion, not an application or default.
fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    assert_eq!(args.len(), 4, "usage: native_corpus_pair <source.wps|--ordinary> <before.docx> <after.docx>");
    let ordinary = args[1] == "--ordinary";
    let bytes = if ordinary {
        craft_doc_binary::write(&craft_wordmodel::Document::from_text("Ordinary DOC control")).expect("generate ordinary DOC")
    } else {
        std::fs::read(&args[1]).expect("SHA-checked public WPS source")
    };
    let before = craft_doc_binary::read_native_wps_for_docx_export_with_table_layout(&bytes).expect("baseline import");
    let after = craft_doc_binary::read_native_wps_for_docx_export_with_split_page_break(&bytes).expect("candidate import");
    assert_eq!(before.settings.split_pg_break_and_para_mark, None);
    if ordinary {
        assert_eq!(after.settings.split_pg_break_and_para_mark, None);
    }
    println!("source_split_page_break={:?}", after.settings.split_pg_break_and_para_mark);
    for (path, doc) in [(&args[2], before), (&args[3], after)] {
        std::fs::write(path, craft_docx::write(&doc).expect("DOCX export")).expect("save isolated DOCX");
    }
}
