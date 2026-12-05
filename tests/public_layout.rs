//! Opt-in compatibility tests against public Writer regression documents.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{env, fs, path::Path};

use wpsio::float_layout::{AnchorOffset, EmuRect, WrapMode, wrap_line};
use wpsio::page_layout::{BinaryFlowBreak, EMU_PER_TWIP as T, FlowBreak};
use wpsio::{BinaryAnchorStory, OoxmlWriter, WriterSource};

const MAIN: &str = "word/document.xml";

#[test]
#[ignore = "requires the pinned fixtures documented in INTEGRATION.md"]
fn public_writer_layout() {
    let dir = env::var_os("WPSIO_COMPLEX_SAMPLES").expect("set WPSIO_COMPLEX_SAMPLES");
    for line in include_str!("public_layout_samples.tsv").lines() {
        let (name, _) = line.split_once('\t').unwrap();
        let path = Path::new(&dir).join(name);
        let bytes = fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        match WriterSource::from_bytes(&bytes).unwrap_or_else(|error| panic!("{name}: {error}")) {
            WriterSource::Ooxml { package, .. } => {
                let source = OoxmlWriter::from_bytes(package).unwrap();
                assert_eq!(source.to_bytes().unwrap(), bytes, "{name}");
                check_ooxml(name, source);
            }
            WriterSource::Binary(source) => {
                assert_eq!(source.to_bytes().unwrap().as_ref(), bytes, "{name}");
                check_binary(name, *source);
            }
        }
    }
}

fn check_ooxml(name: &str, mut source: OoxmlWriter<'_>) {
    let anchors = source.read_floating_anchors(MAIN).unwrap();
    let sections = source.read_page_sections(MAIN).unwrap();
    let tables = source.read_floating_tables(MAIN).unwrap();
    let formatting = source.resolve_formatting(MAIN, MAIN).unwrap();
    let ruby = source.read_ruby_annotations(MAIN).unwrap();
    assert!(!sections.is_empty(), "{name}");

    match name {
        "fdo75722-vml.docx" | "fdo75722-dml.docx" => {
            assert_eq!(anchors.len(), 1);
            assert_eq!(anchors[0].extent, (1_964_690, 1_240_790));
            assert_eq!(anchors[0].mode, WrapMode::None);
        }
        "btlr-frame-vml.docx" => {
            assert_eq!(anchors.len(), 1);
            assert_eq!(anchors[0].mode, WrapMode::Square);
            assert_eq!(anchors[0].distances.left, 180 * T);
            assert_eq!(anchors[0].distances.right, 180 * T);
        }
        "tight-wrap-fromdoc-C12.docx" | "tdf143219_ContourWrap_rotate.docx" => {
            assert_eq!(anchors.len(), 1);
            let anchor = &anchors[0];
            assert_eq!(anchor.mode, WrapMode::Tight);
            assert_eq!(
                anchor.polygon.len(),
                if name.starts_with("tight") { 5 } else { 4 }
            );
            assert_eq!(anchor.polygon.first(), anchor.polygon.last());
        }
        "n777345.docx" => assert!(anchors.is_empty()),
        "saut_page.docx" => {
            let breaks = source.read_flow_breaks(MAIN).unwrap();
            assert_eq!(breaks.len(), 2);
            assert!(breaks.iter().all(|entry| entry.kind == FlowBreak::Page));
        }
        "shapes-with-text.docx" => assert_eq!(anchors.len(), 7),
        "floating-table-section-columns.docx" => {
            assert_eq!(sections.len(), 2);
            assert_eq!(sections[0].column_rectangles(true).unwrap().len(), 2);
            assert_eq!(tables.len(), 1);
            check_table_position(&tables[0].position);
            source
                .edit_xml_element(
                    MAIN,
                    |node| {
                        node.has_tag_name((
                            "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
                            "tblpPr",
                        ))
                    },
                    |text| text.replace("tblpY=\"-87\"", "tblpY=\"-67\""),
                )
                .unwrap();
            let output = source.to_bytes().unwrap();
            let reopened = OoxmlWriter::from_bytes(&output).unwrap();
            let updated = reopened.read_floating_tables(MAIN).unwrap();
            assert_eq!(
                updated[0].position.vertical.offset,
                AnchorOffset::Emu(-68 * T)
            );
            assert_eq!(reopened.read_page_sections(MAIN).unwrap(), sections);
        }
        "tdf87533_bidi.docx" => {
            assert!(
                formatting
                    .iter()
                    .flat_map(|p| &p.runs)
                    .any(|r| r.complex_text().right_to_left)
            );
        }
        "testWORD_phonetic.docx" => {
            assert_eq!(ruby.len(), 1);
            assert_eq!(
                (&*ruby[0].base, &*ruby[0].annotation),
                ("東京", "とうきょう")
            );
            assert_eq!(ruby[0].raise_half_points, Some(20));
        }
        "testWPSAttachment.docx" => {
            let properties = source.read_part("docProps/app.xml").unwrap();
            let props = std::str::from_utf8(&properties).unwrap();
            assert!(props.contains("WPS Office"));
        }
        _ => {}
    }
}

fn check_binary(name: &str, mut source: wpsio::BinaryWriter<'_>) {
    let document = source.document();
    let anchors = document.read_binary_floating_anchors().unwrap();
    let headers = document.section_headers().unwrap();
    let sections = document.read_binary_page_sections().unwrap();
    let breaks = document.read_binary_flow_breaks().unwrap();
    let tables = document.table_structure().unwrap();
    let ruby = document.read_binary_ruby_annotations().unwrap();
    assert!(!headers.is_empty(), "{name}");

    match name {
        "FloatingPictures.doc" => {
            assert!(breaks.is_empty());
            assert_eq!(
                anchors.iter().map(|a| a.mode).collect::<Vec<_>>(),
                [
                    WrapMode::Square,
                    WrapMode::Tight,
                    WrapMode::None,
                    WrapMode::None
                ]
            );
            let tight = &anchors[1];
            assert_eq!(tight.shape_id, 1028);
            assert_eq!(
                tight.polygon,
                [
                    (-216, 0),
                    (-216, 21312),
                    (21600, 21312),
                    (21600, 0),
                    (-216, 0)
                ]
            );
            assert!(anchors[2].behind_text);
            assert!(!anchors[3].behind_text);
        }
        "tdf120761_zOrder.dot" => {
            assert_eq!(anchors.len(), 3);
            assert!(anchors.iter().all(|anchor| {
                anchor.story == BinaryAnchorStory::Header && anchor.cp >= document.fib.ccp_text
            }));
            assert_eq!(
                anchors.iter().map(|a| a.stacking_order).collect::<Vec<_>>(),
                [Some(1), Some(2), Some(3)]
            );
        }
        "pictures_escher.doc" => {
            assert_eq!(anchors.len(), 2);
            assert!(
                anchors
                    .iter()
                    .all(|anchor| anchor.mode == WrapMode::TopBottom)
            );
        }
        "WithArtShapes.doc" => assert_eq!(anchors.len(), 2),
        "image-lazy-read.doc" => assert_eq!(
            breaks,
            [
                BinaryFlowBreak {
                    cp: 0,
                    kind: FlowBreak::Page
                },
                BinaryFlowBreak {
                    cp: 2,
                    kind: FlowBreak::Page
                },
            ],
        ),
        "Bug53453Section.doc" => {
            assert_eq!(sections.len(), 2);
            assert!(breaks.is_empty());
        }
        "page-break.doc" => {
            let formatting = document.formatting().unwrap();
            assert!(formatting.paragraphs.iter().any(|paragraph| {
                formatting
                    .resolve_at(document, paragraph.cp.start)
                    .is_ok_and(|resolved| resolved.page_flow().break_before)
            }));
            assert!(breaks.is_empty());
        }
        "57603-seven_columns.doc" => assert_eq!(tables[0].grid_edges.len(), 8),
        "floating-table-section-columns.doc" => {
            assert_eq!(sections.len(), 2);
            assert_eq!(sections[0].setup.column_rectangles(true).unwrap().len(), 2);
            assert_eq!(tables.len(), 1);
            check_table_position(&tables[0].rows[0].properties.floating_position().unwrap());
        }
        "testWORD_phonetic.doc" => {
            assert_eq!(ruby.len(), 1);
            let annotation = &ruby[0];
            assert_eq!(
                (&*annotation.base, &*annotation.annotation),
                ("東京", "とうきょう")
            );
            assert_eq!(annotation.alignment.as_deref(), Some("distributeSpace"));
            assert_eq!(annotation.annotation_half_points, Some(11));
            assert_eq!(annotation.raise_points, 10);
            let (prefix, _) = document.text.split_once("とうきょう").unwrap();
            let cp = prefix.encode_utf16().count() as u32;
            let field_table = document.table_block(16).unwrap().unwrap().to_vec();
            source.replace_text_range(cp..cp + 5, "おおさかし").unwrap();
            let output = source.to_bytes().unwrap();
            let WriterSource::Binary(reopened) = WriterSource::from_bytes(&output).unwrap() else {
                panic!("edited file changed format");
            };
            let reopened = reopened.document();
            let updated = reopened.read_binary_ruby_annotations().unwrap();
            assert_eq!(updated[0].annotation, "おおさかし");
            assert_eq!(updated[0].cp, annotation.cp);
            assert_eq!(reopened.table_block(16).unwrap().unwrap(), field_table);
        }
        "testWPSAttachment.doc" => {
            let producer: Vec<_> = "WPS Office_11.1.0.10700"
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect();
            assert!(document.container.streams.iter().any(|stream| {
                stream
                    .bytes
                    .windows(producer.len())
                    .any(|piece| piece == producer)
            }));
        }
        _ => {}
    }
}

fn check_table_position(position: &wpsio::FloatingTablePosition) {
    assert_eq!(position.horizontal.relative_from, "margin");
    assert_eq!(position.vertical.relative_from, "paragraph");
    assert_eq!(position.vertical.offset, AnchorOffset::Emu(-88 * T));
    assert_eq!(position.distances.left, 180 * T);
    assert_eq!(position.distances.right, 180 * T);
    assert!(!position.allow_overlap);
    let frame = EmuRect {
        left: 500 * T,
        top: 1000 * T,
        right: 4000 * T,
        bottom: 4000 * T,
    };
    let placed = position
        .place((1000 * T, 200 * T), frame, frame, true)
        .unwrap();
    assert_eq!(placed.object.top, 912 * T);
    assert_eq!(
        wrap_line(0..4000 * T, 950 * T..1000 * T, &[placed]),
        [0..320 * T, 1680 * T..4000 * T]
    );
}

#[test]
#[ignore = "requires pinned FloatingPictures.doc in WPSIO_COMPLEX_SAMPLES"]
fn public_legacy_doc_has_small_caps_all_caps_and_hidden_text() {
    let dir = env::var_os("WPSIO_COMPLEX_SAMPLES").expect("set WPSIO_COMPLEX_SAMPLES");
    let bytes = fs::read(Path::new(&dir).join("FloatingPictures.doc")).unwrap();
    let WriterSource::Binary(source) = WriterSource::from_bytes(&bytes).unwrap() else {
        panic!("expected binary DOC");
    };
    let doc = source.document();
    for (cp, field) in [(2710, "small_caps"), (2724, "all_caps"), (2736, "hidden")] {
        let result = doc.resolve_formatting_at(cp).unwrap().character_visibility().unwrap();
        let option = match field {
            "small_caps" => result.small_caps,
            "all_caps" => result.all_caps,
            "hidden" => result.hidden,
            _ => unreachable!(),
        };
        assert_eq!(option, Some(true), "{field} at CP {cp}");
    }
    assert_eq!(source.to_bytes().unwrap().as_ref(), bytes);
}

#[test]
#[ignore = "requires pinned FloatingPictures.doc in WPSIO_COMPLEX_SAMPLES"]
fn public_legacy_doc_decodes_double_strike() {
    let dir = env::var_os("WPSIO_COMPLEX_SAMPLES").expect("set WPSIO_COMPLEX_SAMPLES");
    let bytes = fs::read(Path::new(&dir).join("FloatingPictures.doc")).unwrap();
    let WriterSource::Binary(source) = WriterSource::from_bytes(&bytes).unwrap() else {
        panic!("expected binary DOC");
    };
    let format = source.document().resolve_formatting_at(2616).unwrap();
    let double = format.character.iter().rev().find(|op| op.opcode == 0x2a53).unwrap();
    assert_eq!(double.operand, [1]);
    assert_eq!(double.attribute(), Some(wpsio::CharAttr::DoubleStrike(true)));
    assert_eq!(format.character_strike().unwrap().double, Some(true));
    assert_eq!(source.to_bytes().unwrap().as_ref(), bytes);
}

#[test]
#[ignore = "requires pinned FloatingPictures.doc in WPSIO_COMPLEX_SAMPLES"]
fn public_legacy_doc_has_comment_reference_and_body() {
    let dir = env::var_os("WPSIO_COMPLEX_SAMPLES").expect("set WPSIO_COMPLEX_SAMPLES");
    let bytes = fs::read(Path::new(&dir).join("FloatingPictures.doc")).unwrap();
    let WriterSource::Binary(source) = WriterSource::from_bytes(&bytes).unwrap() else {
        panic!("expected binary DOC");
    };
    let doc = source.document();
    assert_eq!(
        doc.read_binary_comments().unwrap(),
        [wpsio::BinaryComment { reference_cp: 8392, body: 8893..8913 }],
    );
    assert_eq!(source.to_bytes().unwrap().as_ref(), bytes);
}

#[test]
#[ignore = "requires pinned tdf120761_zOrder.dot in WPSIO_COMPLEX_SAMPLES"]
fn public_legacy_header_textbox_retains_shape_id_and_body() {
    use wpsio::{BinaryTextbox, BinaryTextboxStory};

    let dir = env::var_os("WPSIO_COMPLEX_SAMPLES").expect("set WPSIO_COMPLEX_SAMPLES");
    let bytes = fs::read(Path::new(&dir).join("tdf120761_zOrder.dot")).unwrap();
    let WriterSource::Binary(source) = WriterSource::from_bytes(&bytes).unwrap() else {
        panic!("expected binary DOT");
    };
    assert_eq!(source.document().read_binary_textboxes().unwrap(), [
        BinaryTextbox { story: BinaryTextboxStory::Header, shape_id: 2051, body: 32..48 }
    ]);
    assert_eq!(source.to_bytes().unwrap().as_ref(), bytes);
}

#[test]
#[ignore = "requires pinned WithArtShapes.doc in WPSIO_COMPLEX_SAMPLES"]
fn public_legacy_page_explicitly_stores_horizontal_flow() {
    let dir = env::var_os("WPSIO_COMPLEX_SAMPLES").expect("set WPSIO_COMPLEX_SAMPLES");
    let bytes = fs::read(Path::new(&dir).join("WithArtShapes.doc")).unwrap();
    let WriterSource::Binary(source) = WriterSource::from_bytes(&bytes).unwrap() else {
        panic!("expected binary DOC");
    };
    let sections = source.document().read_binary_page_sections().unwrap();
    assert_eq!(sections[0].text_flow, Some(0));
    assert_eq!(sections[0].setup.text_direction.as_deref(), Some("lrTb"));
    assert_eq!(source.to_bytes().unwrap().as_ref(), bytes);
}

#[test]
#[ignore = "requires the pinned WordArt.docx fixture documented in INTEGRATION.md"]
fn public_wordart_reads_shape_text_without_rendering() {
    let dir = env::var_os("WPSIO_COMPLEX_SAMPLES").expect("set WPSIO_COMPLEX_SAMPLES");
    let bytes = fs::read(Path::new(&dir).join("WordArt.docx")).unwrap();
    let writer = OoxmlWriter::from_bytes(&bytes).unwrap();
    let paths = writer.read_vml_text_paths(MAIN).unwrap();
    assert_eq!(paths.len(), 1);
    let path = &paths[0];
    assert_eq!(path.shape_id.as_deref(), Some("_x0000_i1025"));
    assert_eq!(path.shape_type.as_deref(), Some("#_x0000_t144"));
    assert_eq!(path.text, "WORD-ART");
    assert_eq!(path.style.as_deref(), Some("font-family:\"Arial Black\""));
    assert_eq!(path.fit_shape.as_deref(), Some("t"));
    assert_eq!(path.on, None); // "on" belongs to the type, not the shape.
    assert_eq!(writer.to_bytes().unwrap(), bytes);
}

#[test]
#[ignore = "requires the pinned em.docx fixture documented in INTEGRATION.md"]
fn public_docx_resolves_all_five_emphasis_values() {
    use wpsio::EmphasisMark::{Circle, Cleared, Comma, Dot, UnderDot};

    let dir = env::var_os("WPSIO_COMPLEX_SAMPLES").expect("set WPSIO_COMPLEX_SAMPLES");
    let bytes = fs::read(Path::new(&dir).join("em.docx")).unwrap();
    let writer = OoxmlWriter::from_bytes(&bytes).unwrap();
    let story = writer.resolve_formatting(MAIN, MAIN).unwrap();
    let marks: Vec<_> = story.iter()
        .flat_map(|paragraph| &paragraph.runs)
        .filter_map(|run| run.character_emphasis().unwrap())
        .collect();
    assert_eq!(marks, [Cleared, Dot, Comma, Circle, UnderDot]);
    assert_eq!(writer.to_bytes().unwrap(), bytes);
}

#[test]
#[ignore = "requires the two pinned WPS-authored CZIE templates"]
fn public_wps_templates_keep_red_rule_group_strokes_and_footer_selection() {
    use wpsio::DrawingLinePaint::{Srgb, System};

    let dir = env::var_os("WPSIO_COMPLEX_SAMPLES").expect("set WPSIO_COMPLEX_SAMPLES");
    for (name, red_id, group_id, even_footer) in [
        ("czie-administrative-template.docx", 5, 3, "word/footer2.xml"),
        ("czie-committee-template.docx", 28, 32, "word/footer1.xml"),
    ] {
        let bytes = fs::read(Path::new(&dir).join(name)).unwrap();
        let writer = OoxmlWriter::from_bytes(&bytes).unwrap();
        let anchors = writer.read_floating_anchors(MAIN).unwrap();
        let outlines = writer.read_drawing_shape_outlines(MAIN).unwrap();
        assert_eq!(anchors.len(), 2, "{name}");
        assert_eq!(outlines.len(), 3, "{name}");
        let red = &outlines[0];
        assert_eq!(red.drawing_id, Some(red_id), "{name}");
        assert_eq!(red.drawing_range, anchors[0].xml_range, "{name}");
        assert_eq!(red.paint, Some(Srgb([0xff, 0, 0])), "{name}");
        assert_eq!(red.width_emu, Some(38_100), "{name}");
        assert_eq!(anchors[0].extent, (5_723_255, 24_765), "{name}");
        assert_ne!(outlines[1].shape_range, outlines[2].shape_range, "{name}");
        for outline in &outlines[1..] {
            assert_eq!(outline.drawing_id, Some(group_id), "{name}");
            assert_eq!(outline.drawing_range, anchors[1].xml_range, "{name}");
            assert_eq!(outline.width_emu, Some(19_050), "{name}");
            assert_eq!(outline.paint, Some(System {
                name: "windowText".into(),
                last_rgb: Some([0; 3]),
            }), "{name}");
        }
        let sections = writer.read_section_headers(MAIN).unwrap();
        assert_eq!(sections.len(), 1);
        let page = |first, even| sections[0].for_page(first, even).1.map(|f| f.part.as_str());
        assert_eq!(page(true, false), None, "{name}");
        assert_eq!(page(false, true), Some(even_footer), "{name}");
        assert_eq!(page(false, false), Some("word/footer1.xml"), "{name}");
        assert_eq!(writer.to_bytes().unwrap(), bytes, "{name}");
    }
}

#[test]
#[ignore = "requires public documents with non-equation OLE objects"]
fn ordinary_object_pool_entries_are_not_equations() {
    let dir = env::var_os("WPSIO_COMPLEX_SAMPLES").expect("set WPSIO_COMPLEX_SAMPLES");
    for name in ["FloatingPictures.doc", "testWPSAttachment.doc"] {
        let bytes = fs::read(Path::new(&dir).join(name)).unwrap();
        let WriterSource::Binary(writer) = WriterSource::from_bytes(&bytes).unwrap() else {
            panic!("{name}: not a binary document");
        };
        assert!(writer.read_binary_equation_references().unwrap().is_empty(), "{name}");
        assert_eq!(writer.to_bytes().unwrap().as_ref(), bytes, "{name}");
    }
}

#[test]
#[ignore = "requires two pinned Word binary documents with footnotes and tables"]
fn public_binary_footnote_tables_bind_only_to_their_containing_story() {
    use wpsio::BinaryFootnoteTableBinding;

    let dir = env::var_os("WPSIO_COMPLEX_SAMPLES").expect("set WPSIO_COMPLEX_SAMPLES");
    let read = |name| fs::read(Path::new(&dir).join(name)).unwrap();
    let float_bytes = read("floattable-footnote.doc");
    let WriterSource::Binary(mut float) = WriterSource::from_bytes(&float_bytes).unwrap() else {
        panic!("not a binary document");
    };
    let main_tables = float.document().table_structure().unwrap();
    let notes = float.document().read_binary_footnotes().unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!((notes[0].reference_cp, notes[0].body.clone()), (13, 41..56));
    assert_eq!(main_tables[0].cp, 13..16);
    assert_eq!(main_tables[0].cell_at(13), Some((0, 0)));
    assert!(main_tables[0].rows[0].properties.floating_position().is_some());
    assert!(float.document().bind_binary_footnote_tables(&main_tables).unwrap().is_empty());

    // A real equal-length footnote edit must leave the marker and the floating
    // table in the main story unchanged. The leading special note marker is protected.
    assert!(float.replace_footnote_text(13, 0..1, "X").is_err());
    assert_eq!(float.to_bytes().unwrap().as_ref(), float_bytes);
    float.replace_footnote_text(13, 1..2, "F").unwrap();
    let edited = float.to_bytes().unwrap().into_owned();
    assert_eq!(edited.len(), float_bytes.len());
    assert_eq!(edited.iter().zip(&float_bytes).filter(|(a,b)| a!=b).count(), 1);
    let WriterSource::Binary(mut reopened) = WriterSource::from_bytes(&edited).unwrap() else {
        panic!("edited input is not binary");
    };
    let changed_cp = reopened.document().text.encode_utf16().nth(42).unwrap();
    assert_eq!(changed_cp, u16::from(b'F'));
    assert_eq!(reopened.document().read_binary_footnotes().unwrap(), notes);
    assert_eq!(reopened.document().table_structure().unwrap(), main_tables);
    reopened.replace_footnote_text(13, 1..2, "f").unwrap();
    assert_eq!(reopened.to_bytes().unwrap().as_ref(), float_bytes);

    let embedded = read("tdf71749_with_footnote.doc");
    let WriterSource::Binary(source) = WriterSource::from_bytes(&embedded).unwrap() else {
        panic!("not a binary document");
    };
    let document = source.document();
    let notes = document.read_binary_footnotes().unwrap();
    assert_eq!(
        notes.iter().map(|n| (n.reference_cp, n.body.clone())).collect::<Vec<_>>(),
        [(472, 493..502), (485, 502..550)]
    );
    let mut tables = document.table_structure().unwrap();
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].cp, 524..549);
    assert_eq!(
        document.bind_binary_footnote_tables(&tables).unwrap(),
        [BinaryFootnoteTableBinding { reference_cp: 485, table_index: 0 }]
    );
    tables[0].cp.end = 551;
    assert!(document.bind_binary_footnote_tables(&tables).is_err());
    assert_eq!(source.to_bytes().unwrap().as_ref(), embedded);
}
