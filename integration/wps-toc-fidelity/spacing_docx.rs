//! Same immutable native input and linked TOC path; additionally transfer the DOP mode.
fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    assert_eq!(args.len(), 3, "usage: spacing_docx <verified NDRC .wps> <output.docx>");
    let bytes = std::fs::read(&args[1]).expect("read pinned NDRC source");
    let doc = craft_doc_binary::read_native_wps_for_docx_export_with_spacing(&bytes).expect("native import");
    assert_eq!(doc.settings.character_spacing_control, Some(craft_wordmodel::CharacterSpacingControl::CompressPunctuation));
    let output = craft_docx::write(&doc).expect("write DOCX");
    std::fs::write(&args[2], output).expect("save candidate");
}
