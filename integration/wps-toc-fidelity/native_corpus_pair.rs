//! Test-only paired conversion, not an application or default.
fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    let east_asia = args.get(4).is_some_and(|v| v == "--east-asia");
    let tracking = args.get(4).is_some_and(|v| v == "--tracking-only");
    let insets = args.get(4).is_some_and(|v| v == "--header-insets");
    assert!(args.len() == 4 || args.len() == 5 && (east_asia || tracking || insets), "usage: native_corpus_pair <source.wps|--ordinary> <before.docx> <after.docx> [--east-asia|--tracking-only|--header-insets]");
    let ordinary = args[1] == "--ordinary";
    let bytes = if ordinary {
        craft_doc_binary::write(&craft_wordmodel::Document::from_text("Ordinary DOC control")).expect("generate ordinary DOC")
    } else {
        std::fs::read(&args[1]).expect("SHA-checked public WPS source")
    };
    let before = if insets {
        craft_doc_binary::read_native_wps_for_docx_export_with_tracking(&bytes).expect("tracking baseline import")
    } else if east_asia || tracking {
        craft_doc_binary::read_native_wps_for_docx_export_with_split_page_break(&bytes).expect("baseline import")
    } else {
        craft_doc_binary::read_native_wps_for_docx_export_with_table_layout(&bytes).expect("baseline import")
    };
    let after = if east_asia {
        craft_doc_binary::read_native_wps_for_docx_export_with_east_asia(&bytes).expect("candidate import")
    } else if insets {
        craft_doc_binary::read_native_wps_for_docx_export_with_header_insets(&bytes).expect("inset candidate import")
    } else if tracking {
        craft_doc_binary::read_native_wps_for_docx_export_with_tracking(&bytes).expect("tracking-only candidate import")
    } else {
        craft_doc_binary::read_native_wps_for_docx_export_with_split_page_break(&bytes).expect("candidate import")
    };
    if !east_asia && !tracking && !insets { assert_eq!(before.settings.split_pg_break_and_para_mark, None); }
    if ordinary {
        assert_eq!(after.settings.split_pg_break_and_para_mark, None);
    }
    println!("source_split_page_break={:?}", after.settings.split_pg_break_and_para_mark);
    for (path, doc) in [(&args[2], before), (&args[3], after)] {
        std::fs::write(path, craft_docx::write(&doc).expect("DOCX export")).expect("save isolated DOCX");
    }
}
