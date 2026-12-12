//! The SHA-gated verified native source from run.py; no production default.
fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    assert_eq!(args.len(), 3, "usage: split_page_break_docx <verified NDRC .wps> <output.docx>");
    let bytes = std::fs::read(&args[1]).expect("source");
    let doc = craft_doc_binary::read_native_wps_for_docx_export_with_split_page_break(&bytes).expect("isolated native import");
    assert_eq!(doc.settings.split_pg_break_and_para_mark, Some(true), "Dop2003.Copts bit 27");
    let cand = craft_docx::write(&doc).expect("candidate");
    std::fs::write(&args[2], cand).expect("save candidate");
}
