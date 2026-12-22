//! Verify native row width corroboration and DOP balancing without changing the default reader.
fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    assert_eq!(args.len(), 4);
    let data = if args[1] == "--ordinary" {
        craft_doc_binary::write(&craft_wordmodel::Document::from_text("Ordinary control")).unwrap()
    } else {
        std::fs::read(&args[1]).unwrap()
    };
    let views = [
        craft_doc_binary::read_native_wps_for_docx_export_with_header_page(&data).unwrap(),
        craft_doc_binary::read_native_wps_for_docx_export_with_dxa_balance(&data).unwrap(),
    ];
    for (doc, path) in views.iter().zip(&args[2..]) {
        std::fs::write(path, craft_docx::write(doc).unwrap()).unwrap();
    }
}
