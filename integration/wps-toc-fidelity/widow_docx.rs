//! Conversion of the SHA-pinned native NDRC fixture, not a production entry point.
fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    assert_eq!(args.len(), 3, "usage: widow_docx <verified NDRC .wps> <output.docx>");
    let bytes = std::fs::read(&args[1]).expect("read pinned NDRC source");
    let doc = craft_doc_binary::read_native_wps_for_docx_export_with_widow(&bytes).expect("native import");
    let anchor = "“十三五”时期是全面建成小康社会决胜阶段";
    let mut target = doc.body.iter().filter_map(|b| b.as_para()).filter(|p| p.text.starts_with(anchor));
    let p = target.next().expect("unique target paragraph");
    assert!(target.next().is_none());
    assert_eq!(p.props.style.as_deref(), Some("Normal"));
    assert_eq!(p.props.widow_control, None, "this paragraph inherits, never inject a direct Off");
    assert!(!doc.styles.resolve_para(&p.props).widow_control, "must resolve inherited source Off");
    let normal = doc.styles.styles.iter().find(|s| s.id == "Normal").expect("source style");
    assert_eq!(normal.para.widow_control, Some(false));
    assert_eq!(doc.settings.character_spacing_control, Some(craft_wordmodel::CharacterSpacingControl::CompressPunctuation));
    let output = craft_docx::write(&doc).expect("write DOCX");
    std::fs::write(&args[2], output).expect("save candidate");
}
