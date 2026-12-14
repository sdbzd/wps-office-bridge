//! Verify native row width corroboration and DOP balancing without changing the default reader.
use std::io::Write;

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
    assert_ne!(args[2], args[3], "baseline and candidate paths must differ");
    for path in &args[2..] {
        assert!(!std::path::Path::new(path).exists(), "use fresh output paths");
    }
    let bytes = views.iter().map(|doc| craft_docx::write(doc).unwrap()).collect::<Vec<_>>();
    for (data, path) in bytes.iter().zip(&args[2..]) {
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(path).unwrap();
        file.write_all(data).unwrap();
    }
}
