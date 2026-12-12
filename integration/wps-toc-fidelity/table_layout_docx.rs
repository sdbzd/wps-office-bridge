//! Source-proven native layout comparison, not a GUI/export default.
use std::sync::Arc;
use craft_wordmodel::{Block, Cell, Document, Paragraph, Row, Table, props::CellProps};

fn plain_doc_control() {
    let mut input = Document::from_text("Plain compound-file .doc");
    let row = || Row {
        cells: (0..2).map(|_| Cell {
            props: CellProps { span: 1, ..Default::default() },
            blocks: vec![Arc::new(Block::Para(Paragraph::new()))],
            controls: Default::default(),
        }).collect(),
        props: Default::default(),
        controls: Default::default(),
    };
    input.body.push(Arc::new(Block::Table(Table {
        props: Default::default(), grid: vec![100.0, 200.0], rows: vec![row(), row()],
        controls: Default::default(),
    })));
    let doc = craft_doc_binary::write(&input).expect("plain DOC fixture");
    let base = craft_doc_binary::read_native_wps_for_docx_export_with_widow(&doc).expect("plain DOC control");
    let test = craft_doc_binary::read_native_wps_for_docx_export_with_table_layout(&doc).expect("plain DOC control");
    assert!(base.body.iter().filter_map(|b| b.as_table()).any(|t| t.grid.len() == 2 && !t.props.fixed));
    assert_eq!(base.body, test.body, "ordinary DOC has no native evidence and must not change");
}

fn main() {
    plain_doc_control();
    let args: Vec<_> = std::env::args_os().collect();
    assert_eq!(args.len(), 3, "usage: table_layout_docx <verified native WPS> <output.docx>");
    let bytes = std::fs::read(&args[1]).expect("source");
    let doc = craft_doc_binary::read_native_wps_for_docx_export_with_table_layout(&bytes).expect("source-grounded native test import");
    let output = craft_docx::write(&doc).expect("candidate DOCX");
    std::fs::write(&args[2], output).expect("save candidate");
}
