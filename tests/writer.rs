//! Self-contained compatibility fixtures independent of WPS_SAMPLES.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::{Cursor, Write};

use wpsio::container::{Container, locate_stream};
use wpsio::fkp::{FkpEntry, build_plcf_bte};
use wpsio::{Clx, Piece, WriterSource, Zip, ZipEntry};

fn u16_at(bytes: &mut [u8], at: usize, value: u16) {
    bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

fn u32_at(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn fixture(version: cfb::Version) -> Vec<u8> {
    fixture_with_prms(version, vec![], [0; 3])
}

fn fixture_with_prms(version: cfb::Version, prcs: Vec<Vec<u8>>, words: [u16; 3]) -> Vec<u8> {
    let mut word = vec![0; 6144];
    u16_at(&mut word, 0, 0xa5ec);
    u16_at(&mut word, 2, 0xc1);
    u16_at(&mut word, 0x0a, 0x0201); // fDot and 1Table
    u32_at(&mut word, 0x18, 0x800);
    u32_at(&mut word, 0x1c, 0x901);
    u16_at(&mut word, 0x20, 14);
    u16_at(&mut word, 0x3e, 22);
    u32_at(&mut word, 0x4c, 5);
    u16_at(&mut word, 0x98, 93);
    let mut table = Vec::new();
    let mut block = |index: usize, bytes: &[u8]| {
        u32_at(&mut word, 0x9a + index * 8, table.len() as u32);
        u32_at(&mut word, 0x9e + index * 8, bytes.len() as u32);
        table.extend_from_slice(bytes);
    };

    let mut style = vec![0; 20];
    u16_at(&mut style, 0, 18);
    u16_at(&mut style, 2, 2);
    u16_at(&mut style, 4, 10);
    style.extend_from_slice(&[0, 0]); // empty slot 0
    let mut definition = vec![0; 10];
    u16_at(&mut definition, 2, 0xfff1); // paragraph, no parent
    u16_at(&mut definition, 4, 2);
    definition.extend_from_slice(&1_u16.to_le_bytes());
    definition.extend_from_slice(&('标' as u16).to_le_bytes());
    definition.extend_from_slice(&[0, 0, 2, 0, 1, 0, 3, 0, 0x35, 0x08, 1]);
    style.extend_from_slice(&(definition.len() as u16).to_le_bytes());
    style.extend_from_slice(&definition);
    block(1, &style);

    let mut sed = [0; 20];
    u32_at(&mut sed, 4, 6); // The final CP includes the document terminator.
    u32_at(&mut sed, 10, 0xa00);
    block(6, &sed);

    for (index, pn) in [(12, 8), (13, 9)] {
        block(
            index,
            &build_plcf_bte(&[FkpEntry {
                fc_start: 0x800,
                fc_end: 0x901,
                pn,
            }]),
        );
    }
    let clx = Clx {
        prcs,
        pieces: vec![
            Piece {
                cp_start: 0,
                cp_end: 1,
                fc: 0x1200,
                compressed: true,
            },
            Piece {
                cp_start: 1,
                cp_end: 2,
                fc: 0x800,
                compressed: false,
            },
            Piece {
                cp_start: 2,
                cp_end: 5,
                fc: 0x820,
                compressed: false,
            },
        ],
    };
    let mut clx_bytes = clx.to_bytes();
    let first_pcd = clx_bytes.len() - words.len() * 8;
    for (index, word) in words.into_iter().enumerate() {
        u16_at(&mut clx_bytes, first_pcd + index * 8 + 6, word);
    }
    block(33, &clx_bytes);

    word[0xa00..0xa0a].copy_from_slice(&[8, 0, 0x1f, 0xb0, 0xd0, 0x2f, 0x21, 0xb0, 0xa0, 5]);
    word[0x900] = 0x80; // compressed Euro sign
    let encoded: Vec<_> = "😀好\r".encode_utf16().collect();
    u16_at(&mut word, 0x800, encoded[0]);
    for (index, unit) in encoded[1..].iter().enumerate() {
        u16_at(&mut word, 0x820 + index * 2, *unit);
    }

    for pn in [8, 9] {
        let page = &mut word[pn * 512..(pn + 1) * 512];
        u32_at(page, 0, 0x800);
        u32_at(page, 4, 0x901);
        page[8] = 250;
        page[511] = 1;
        if pn == 8 {
            page[500..504].copy_from_slice(&[3, 0x35, 0x08, 1]); // bold
        } else {
            // Style slot 1, row terminator flag and a disabled repeating header.
            page[500..509].copy_from_slice(&[0, 4, 1, 0, 0x17, 0x24, 1, 0x04, 0x34]);
            page[509] = 0;
        }
    }

    let mut cf = cfb::CompoundFile::create_with_version(version, Cursor::new(Vec::new())).unwrap();
    cf.create_storage("/ObjectPool").unwrap();
    for (name, bytes) in [
        ("/WordDocument", word.as_slice()),
        ("/1Table", table.as_slice()),
        ("/ObjectPool/WordDocument", b"nested document"),
        ("/WpsCustomData", b"unknown WPS extension"),
    ] {
        let mut stream = cf.create_stream(name).unwrap();
        stream.write_all(bytes).unwrap();
        stream.flush().unwrap();
    }
    cf.flush().unwrap();
    cf.into_inner().into_inner()
}

#[test]
fn binary_writer_preserves_formatting_and_extensions_in_both_cfb_versions() {
    for version in [cfb::Version::V3, cfb::Version::V4] {
        let input = fixture(version);
        let WriterSource::Binary(mut source) = WriterSource::from_bytes(&input).unwrap() else {
            panic!("expected binary Writer");
        };
        assert_eq!(source.document().text, "€😀好\r");
        assert_eq!(source.to_bytes().unwrap().as_ref(), input);

        let format = source.document().formatting().unwrap();
        assert_eq!(format.styles.as_ref().unwrap().styles[0].istd, 1);
        assert_eq!(format.styles.as_ref().unwrap().styles[0].name, "标");
        assert_eq!(
            format.styles.as_ref().unwrap().styles[0].grupe[0].opcode,
            0x0835
        );
        let ranges: Vec<_> = format.characters.iter().map(|run| run.cp.clone()).collect();
        assert_eq!(ranges, [0..1, 1..2, 2..5]);
        assert!(format.paragraphs.iter().all(|run| run.record.istd == 1));

        assert!(source.replace_text_range(0..1, "字").is_err()); // compressed piece
        assert!(source.replace_text_range(1..2, "X").is_err()); // half a surrogate pair
        assert!(source.replace_text_range(4..5, "!").is_err()); // paragraph mark
        assert_eq!(source.to_bytes().unwrap().as_ref(), input);

        source.replace_text_range(0..4, "£😃新").unwrap();
        let output = source.to_bytes().unwrap();
        let WriterSource::Binary(reopened) = WriterSource::from_bytes(&output).unwrap() else {
            panic!("expected binary Writer");
        };
        assert_eq!(reopened.document().text, "£😃新\r");
        assert_eq!(reopened.document().formatting().unwrap(), format);
        assert_eq!(output.len(), input.len());

        let slots = locate_stream(&input, "WordDocument").unwrap();
        let sector_size = match version {
            cfb::Version::V3 => 512,
            cfb::Version::V4 => 4096,
        };
        let file_offset = |fc: usize| slots[fc / sector_size] + fc % sector_size;
        let actual: Vec<_> = input
            .iter()
            .zip(output.iter())
            .enumerate()
            .filter_map(|(i, (old, new))| (old != new).then_some(i))
            .collect();
        let mut expected = [
            file_offset(0x820),
            file_offset(0x822),
            file_offset(0x823),
            file_offset(0x900),
        ];
        expected.sort_unstable();
        assert_eq!(actual, expected);
    }
}

#[test]
fn binary_whole_text_in_place_never_moves_or_introduces_structure_codes() {
    for version in [cfb::Version::V3, cfb::Version::V4] {
        let input = fixture(version);
        let mut doc = wpsio::WpsDocument::from_bytes(&input).unwrap();
        assert_eq!(doc.text, "€😀好\r");
        let before = doc.clone();
        let format = doc.formatting().unwrap();
        assert_eq!(doc.clx.total_chars(), 5);

        // A genuinely short input must still fail the UTF-16 length check.
        assert!(matches!(
            doc.set_text_in_place("€😀"),
            Err(wpsio::WpsError::Write(message)) if message.contains("replacement needs 5 UTF-16 units, got 3")
        ));

        // The replacements below already contain five units, so the legacy
        // normalizer (which appends CR only at current - 1 units) cannot hide
        // the structure-code failure behind a length rejection.
        for invalid in [
            "€😀好!",          // removes the final paragraph mark
            "€😀\r好",         // moves the paragraph mark
            "€😀\u{7}\r",      // invents a table cell boundary
            "€😀\u{1}\r",      // invents an inline object
            "€😀\u{13}\r",     // invents a field start
        ] {
            assert_eq!(invalid.encode_utf16().count(), 5);
            assert!(matches!(
                doc.set_text_in_place(invalid),
                Err(wpsio::WpsError::Write(message)) if message.contains("control code")
            ), "{invalid:?}");
            assert_eq!(doc.text, before.text);
            assert_eq!(doc.fib, before.fib);
            assert_eq!(doc.clx.to_bytes(), before.clx.to_bytes());
            assert_eq!(doc.table.bytes(), before.table.bytes());
            assert_eq!(doc.stream_names(), before.stream_names());
            for name in before.stream_names() {
                assert_eq!(
                    doc.container.require(name).unwrap(),
                    before.container.require(name).unwrap(),
                );
            }
        }

        // Existing newline normalization and implicit final paragraph mark
        // still support ordinary edits through the same public entry point.
        doc.set_text_in_place("€😀新").unwrap();
        assert_eq!(doc.text, "€😀新\r");
        doc.set_text_in_place("£😃好\r\n").unwrap();
        let output = doc.to_bytes().unwrap();
        let reopened = wpsio::WpsDocument::from_bytes(&output).unwrap();
        assert_eq!(reopened.text, "£😃好\r");
        assert_eq!(reopened.formatting().unwrap(), format);
        for name in before.stream_names().into_iter().filter(|name| *name != "WordDocument") {
            assert_eq!(
                reopened.container.require(name).unwrap(),
                before.container.require(name).unwrap(),
            );
        }
    }
}

#[test]
fn nested_stream_edits_are_exact_and_failures_leave_the_image_unchanged() {
    let original = fixture(cfb::Version::V4);
    let mut container = Container::from_bytes(&original).unwrap();
    let stream_count = container.streams.len();
    assert_eq!(
        container.require("ObjectPool/WordDocument").unwrap(),
        b"nested document"
    );
    container.set("ObjectPool/WordDocument", b"Nested document".to_vec());
    assert_eq!(container.streams.len(), stream_count);
    let mut output = original.clone();
    container.apply_in_place(&mut output).unwrap();
    let expected = locate_stream(&original, "ObjectPool/WordDocument").unwrap()[0];
    assert_eq!(output[expected], b'N');
    output[expected] = original[expected];
    assert_eq!(output, original);

    container.set("WpsCustomData", Vec::new());
    assert!(container.apply_in_place(&mut output).is_err());
    assert_eq!(output, original);

    let rebuilt = Container::from_bytes(&original)
        .unwrap()
        .to_bytes()
        .unwrap();
    let reopened = Container::from_bytes(&rebuilt).unwrap();
    assert_eq!(
        reopened.require("ObjectPool/WordDocument").unwrap(),
        b"nested document"
    );
}

#[test]
fn ooxml_template_routes_by_manifest_and_keeps_original_package() {
    let content = r#"<?xml version="1.0" encoding="UTF-16"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/custom/main.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.template.main+xml"/></Types>"#;
    let xml = [
        vec![0xff, 0xfe],
        content.encode_utf16().flat_map(u16::to_le_bytes).collect(),
    ]
    .concat();
    let zip = Zip {
        entries: [
            ("[Content_Types].xml", xml),
            ("custom/main.xml", b"<document/>".to_vec()),
            ("word/styles.xml", b"<styles/>".to_vec()),
            ("wps/unknown.bin", vec![1, 2, 3]),
        ]
        .into_iter()
        .map(|(name, bytes)| ZipEntry {
            name: name.into(),
            bytes,
            directory: false,
        })
        .collect(),
    };
    let bytes = zip.to_bytes();
    let source = WriterSource::from_bytes(&bytes).unwrap();
    assert_eq!(source.format().extension(), "wptx");
    let WriterSource::Ooxml { package, .. } = source else {
        panic!("expected OOXML Writer");
    };
    assert_eq!(package.as_ptr(), bytes.as_ptr());
    assert_eq!(package, bytes);
}

#[test]
fn cfb_v3_patches_a_stream_using_chained_difat() {
    let mut cf =
        cfb::CompoundFile::create_with_version(cfb::Version::V3, Cursor::new(Vec::new())).unwrap();
    {
        let mut stream = cf.create_stream("/Large").unwrap();
        stream.write_all(&vec![0x41; 8 * 1024 * 1024]).unwrap();
        stream.flush().unwrap();
    }
    let original = cf.into_inner().into_inner();
    assert_ne!(&original[0x48..0x4c], &[0; 4]);

    let mut patch = Container::from_bytes(&original).unwrap();
    patch.streams[0].bytes[8 * 1024 * 1024 - 1] = 0x42;
    let mut output = original.clone();
    patch.apply_in_place(&mut output).unwrap();
    assert_eq!(
        original.iter().zip(&output).filter(|(a, b)| a != b).count(),
        1
    );
    assert_eq!(Container::from_bytes(&output).unwrap(), patch);
}

#[test]
fn paragraph_properties_resolve_the_data_stream_payload() {
    let original = fixture(cfb::Version::V3);
    let mut container = Container::from_bytes(&original).unwrap();
    container.set("Data", vec![0, 0, 3, 0, 0x16, 0x24, 1]);
    let document = wpsio::WpsDocument::from_container(container).unwrap();
    let mut run = wpsio::PapxRun {
        fc_start: 0,
        fc_end: 1,
        istd: 1,
        papx: vec![0x46, 0x66, 2, 0, 0, 0],
    };
    assert_eq!(
        document.paragraph_properties(&run).unwrap().as_ref(),
        [0x16, 0x24, 1]
    );
    run.papx[2] = 100;
    assert!(document.paragraph_properties(&run).is_err());
}

#[test]
fn binary_style_and_section_edits_keep_their_physical_records() {
    let input = fixture(cfb::Version::V3);
    let WriterSource::Binary(mut writer) = WriterSource::from_bytes(&input).unwrap() else {
        panic!("expected binary Writer");
    };
    let sections = writer.document().layout_sections().unwrap();
    assert_eq!(sections[0].cp, 0..5);
    assert_eq!(sections[0].modifiers[1].operand, 1440_u16.to_le_bytes());

    let original_style = writer.document().table_block(1).unwrap().unwrap().to_vec();
    let mut style = original_style.clone();
    let size = style.len();
    assert!(writer.replace_style_sheet(&style[..size - 1]).is_err());
    assert!(writer.replace_section_operand(0, 0xb024, &[0, 0]).is_err());
    assert_eq!(writer.to_bytes().unwrap().as_ref(), input);

    style[size - 1] = 0; // Normalise the named style's stored bold flag.
    writer.replace_style_sheet(&style).unwrap();
    writer
        .replace_section_operand(0, 0xb021, &720_u16.to_le_bytes())
        .unwrap();
    writer.replace_table_row_operand(4, 0x3404, &[1]).unwrap();
    let output = writer.to_bytes().unwrap();
    // The three unrelated edits must compose in either order.
    let WriterSource::Binary(mut reversed) = WriterSource::from_bytes(&input).unwrap() else {
        panic!("expected binary Writer");
    };
    reversed.replace_table_row_operand(4, 0x3404, &[1]).unwrap();
    reversed
        .replace_section_operand(0, 0xb021, &720_u16.to_le_bytes())
        .unwrap();
    reversed.replace_style_sheet(&style).unwrap();
    assert_eq!(reversed.to_bytes().unwrap(), output);

    let WriterSource::Binary(mut reopened) = WriterSource::from_bytes(&output).unwrap() else {
        panic!("expected binary Writer");
    };
    assert_eq!(
        reopened.document().table_block(1).unwrap(),
        Some(style.as_slice())
    );
    let sections = reopened.document().layout_sections().unwrap();
    assert_eq!(sections[0].modifiers[1].operand, 720_u16.to_le_bytes());
    let binary = reopened.document().read_binary_page_sections().unwrap();
    assert_eq!(binary[0].cp, 0..5);
    let body = binary[0].setup.column_rectangles(true).unwrap();
    assert_eq!(body[0].left, 720 * wpsio::page_layout::EMU_PER_TWIP);
    let properties = reopened.document().formatting().unwrap();
    let row = reopened
        .document()
        .table_row_properties(&properties.paragraphs[0].record)
        .unwrap()
        .unwrap();
    assert_eq!(row.repeat_header, Some(true));
    assert_eq!(reopened.document().text, "€😀好\r");
    assert_eq!(
        input
            .iter()
            .zip(output.iter())
            .filter(|(before, after)| before != after)
            .count(),
        4
    );
    // Revert only the named style. Keep the independent margin and table edits.
    reopened.replace_style_sheet(&original_style).unwrap();
    let restored_style = reopened.to_bytes().unwrap();
    let WriterSource::Binary(partial) = WriterSource::from_bytes(&restored_style).unwrap() else {
        panic!("expected binary Writer");
    };
    assert_eq!(
        partial.document().table_block(1).unwrap(),
        Some(original_style.as_slice())
    );
    assert_eq!(
        partial.document().layout_sections().unwrap()[0].modifiers[1].operand,
        720_u16.to_le_bytes()
    );
    let formatting = partial.document().formatting().unwrap();
    assert_eq!(
        partial
            .document()
            .table_row_properties(&formatting.paragraphs[0].record)
            .unwrap()
            .unwrap()
            .repeat_header,
        Some(true)
    );

    // Reopening and reverting the other edits restores every original byte.
    reopened
        .replace_section_operand(0, 0xb021, &1440_u16.to_le_bytes())
        .unwrap();
    reopened.replace_table_row_operand(4, 0x3404, &[0]).unwrap();
    assert_eq!(reopened.to_bytes().unwrap().as_ref(), input);
}

#[test]
fn binary_page_geometry_uses_dop_gutter_and_sepx_page_number_style() {
    use wpsio::page_layout::{BinaryBindingMode, EMU_PER_TWIP};

    let input = fixture(cfb::Version::V3);
    let mut container = Container::from_bytes(&input).unwrap();
    let mut word = container.require("WordDocument").unwrap().to_vec();
    let mut table = container.require("1Table").unwrap().to_vec();
    let extra = [
        0x22, 0xb0, 0xd0, 2, // right margin, 720 twips
        0x25, 0xb0, 120, 0, // gutter, 120 twips
        0x0e, 0x30, 2, // lower Roman page numbers
        0x11, 0x30, 1, // restart page numbering
        0x1c, 0x50, 4, 0, // starting page number
    ];
    u16_at(&mut word, 0xa00, 8 + extra.len() as u16);
    word[0xa0a..0xa0a + extra.len()].copy_from_slice(&extra);
    let dop_start = table.len();
    u32_at(&mut word, 0x9a + 31 * 8, dop_start as u32);
    u32_at(&mut word, 0x9e + 31 * 8, 84);
    table.extend([0; 84]);
    table[dop_start + 6] = 0x20;
    table[dop_start + 83] = 0x80;
    container.set("WordDocument", word);
    container.set("1Table", table);
    let input = container.to_bytes().unwrap();
    let WriterSource::Binary(mut source) = WriterSource::from_bytes(&input).unwrap() else {
        panic!("expected binary Writer");
    };
    let doc = source.document();
    let setup = &doc.read_binary_page_sections().unwrap()[0].setup;
    assert!(setup.mirrored_margins && !setup.gutter_at_top);
    assert_eq!(
        setup.column_rectangles(true).unwrap()[0].left,
        1560 * EMU_PER_TWIP
    );
    assert_eq!(
        setup.column_rectangles(false).unwrap()[0].left,
        720 * EMU_PER_TWIP
    );
    assert_eq!(setup.page_number_start, Some(4));
    assert_eq!(setup.page_number_format.as_deref(), Some("lowerRoman"));
    assert_eq!(
        doc.layout_sections().unwrap()[0]
            .binary_page_number_label(4)
            .as_deref(),
        Some("iv")
    );

    source.set_binding_mode(BinaryBindingMode::Top).unwrap();
    let output = source.to_bytes().unwrap();
    assert_eq!(output.len(), input.len());
    assert_eq!(
        input
            .iter()
            .zip(output.iter())
            .filter(|(old, new)| old != new)
            .count(),
        1
    );
    let doc = wpsio::WpsDocument::from_bytes(&output).unwrap();
    let setup = &doc.read_binary_page_sections().unwrap()[0].setup;
    assert!(!setup.mirrored_margins && setup.gutter_at_top);
    assert_eq!(
        setup.column_rectangles(true).unwrap()[0].top,
        1560 * EMU_PER_TWIP
    );
}

#[test]
fn binary_section_footnote_placement_round_trips_as_one_byte() {
    use wpsio::page_layout::FootnoteLayout;

    let input = fixture(cfb::Version::V3);
    let mut container = Container::from_bytes(&input).unwrap();
    let mut word = container.require("WordDocument").unwrap().to_vec();
    u16_at(&mut word, 0xa00, 11);
    word[0xa0a..0xa0d].copy_from_slice(&[0x3b, 0x30, 1]);
    container.set("WordDocument", word);
    let input = container.to_bytes().unwrap();
    let WriterSource::Binary(mut writer) = WriterSource::from_bytes(&input).unwrap() else {
        panic!("expected binary Writer");
    };
    let section = |doc: &wpsio::WpsDocument| {
        doc.layout_sections().unwrap()[0]
            .stored_footnote_layout()
            .unwrap()
    };
    assert_eq!(section(writer.document()), Some(FootnoteLayout::PageBottom));
    assert!(
        writer
            .set_section_footnote_layout(0, FootnoteLayout::ColumnBottom)
            .is_err()
    );
    assert_eq!(writer.to_bytes().unwrap().as_ref(), input);
    writer
        .set_section_footnote_layout(0, FootnoteLayout::BeneathText)
        .unwrap();
    let output = writer.to_bytes().unwrap();
    assert_eq!(output.len(), input.len());
    assert_eq!(
        output
            .iter()
            .zip(&input)
            .filter(|(new, old)| new != old)
            .count(),
        1
    );
    assert_eq!(
        section(&wpsio::WpsDocument::from_bytes(&output).unwrap()),
        Some(FootnoteLayout::BeneathText)
    );
}

#[test]
fn binary_table_row_exposes_direct_geometry_and_repeat_header() {
    let input = fixture(cfb::Version::V3);
    let doc = wpsio::WpsDocument::from_bytes(&input).unwrap();
    let row = wpsio::PapxRun {
        fc_start: 0,
        fc_end: 5,
        istd: 1,
        papx: vec![
            0x17, 0x24, 1, // row terminator
            0x04, 0x34, 1, // repeat header
            0x66, 0x34, 1, // avoid splitting across pages
            0x08, 0xd6, 8, 0, 2, 0, 0, 0xD0, 2, 0xA0, 5, // two columns
            0x07, 0x94, 0xD4, 0xFE, // exact height of 300 twips
        ],
    };
    let props = doc.table_row_properties(&row).unwrap().unwrap();
    assert_eq!(props.column_boundaries, Some(vec![0, 720, 1440]));
    assert_eq!(props.repeat_header, Some(true));
    assert_eq!(props.cannot_split, Some(true));
    assert_eq!(props.height, Some(-300));
}

#[test]
fn style_chain_preserves_base_order_and_rejects_cycles() {
    let input = fixture(cfb::Version::V3);
    let doc = wpsio::WpsDocument::from_bytes(&input).unwrap();
    let mut sheet = doc.formatting().unwrap().styles.unwrap();
    let mut derived = sheet.styles[0].clone();
    derived.istd = 2;
    derived.istd_base = Some(1);
    sheet.styles.push(derived);
    let ids: Vec<_> = sheet
        .inheritance_chain(2)
        .unwrap()
        .iter()
        .map(|style| style.istd)
        .collect();
    assert_eq!(ids, [1, 2]);

    sheet.styles[0].istd_base = Some(2);
    assert!(sheet.inheritance_chain(2).is_err());
}

#[test]
fn binary_lookups_apply_style_modifiers_then_resolve_relative_character_toggles() {
    let fixture = fixture(cfb::Version::V3);
    let mut doc = wpsio::WpsDocument::from_bytes(&fixture).unwrap();
    let mut stream = doc.container.require("WordDocument").unwrap().to_vec();
    // The named style supplies bold; direct CHPX inverts that style value.
    stream[8 * 512 + 503] = 0x81;
    doc.container.set("WordDocument", stream);
    let format = doc.resolve_formatting_at(3).unwrap();
    assert_eq!(format.paragraph_style, 1);
    let bold: Vec<_> = format
        .character
        .iter()
        .filter(|p| p.opcode == 0x0835)
        .map(|p| p.operand[0])
        .collect();
    assert_eq!(bold, [1, 0]);
    assert!(doc.resolve_formatting_at(99).is_err());
}

#[test]
fn binary_piece_modifiers_follow_character_and_paragraph_boundaries_and_round_trip() {
    let italic = (1 << 8) | (0x56 << 1);
    let input = fixture_with_prms(
        cfb::Version::V3,
        vec![vec![0x05, 0x24, 1, 0x35, 0x08, 0]],
        [0, italic, 1],
    );
    let WriterSource::Binary(mut source) = WriterSource::from_bytes(&input).unwrap() else {
        panic!("expected binary Writer");
    };
    let doc = source.document();
    assert_eq!(doc.piece_modifier_word(1).unwrap(), italic);
    let short = doc.piece_modifiers(1).unwrap();
    assert_eq!(
        (short[0].opcode, short[0].operand.as_slice()),
        (0x0836, &[1][..])
    );
    let complex = doc.piece_modifiers(4).unwrap();
    assert_eq!(
        complex.iter().map(|p| p.opcode).collect::<Vec<_>>(),
        [0x2405, 0x0835]
    );

    let before_break = doc.resolve_formatting_at(1).unwrap();
    let at_break = doc.resolve_formatting_at(4).unwrap();
    let last = |ops: &[wpsio::Sprm], opcode| {
        ops.iter()
            .rev()
            .find(|op| op.opcode == opcode)
            .map(|op| op.operand[0])
    };
    assert_eq!(before_break.paragraph_style, 1);
    assert_eq!(last(&before_break.paragraph, 0x2405), Some(1));
    assert_eq!(at_break.paragraph, before_break.paragraph);
    assert_eq!(last(&before_break.character, 0x0836), Some(1));
    assert_eq!(last(&before_break.character, 0x0835), Some(1));
    assert_eq!(last(&at_break.character, 0x0836), None);
    assert_eq!(last(&at_break.character, 0x0835), Some(0));

    assert_eq!(source.to_bytes().unwrap().as_ref(), input);
    source.replace_text_range(3..4, "新").unwrap();
    let output = source.to_bytes().unwrap();
    let reopened = wpsio::WpsDocument::from_bytes(&output).unwrap();
    assert_eq!(reopened.text, "€😀新\r");
    assert_eq!(reopened.resolve_formatting_at(1).unwrap(), before_break);
    assert_eq!(reopened.resolve_formatting_at(4).unwrap(), at_break);
    assert_eq!(
        reopened.container.require("1Table").unwrap(),
        Container::from_bytes(&input)
            .unwrap()
            .require("1Table")
            .unwrap(),
    );

    let invalid = fixture_with_prms(cfb::Version::V3, vec![], [0, 0, 3]);
    let invalid = wpsio::WpsDocument::from_bytes(&invalid).unwrap();
    assert_eq!(invalid.piece_modifier_word(4).unwrap(), 3);
    assert!(invalid.piece_modifiers(4).is_err());
    assert!(invalid.resolve_formatting_at(0).is_ok());
}

#[test]
fn binary_section_headers_use_global_story_ranges_and_preserve_guards() {
    use wpsio::HeaderFooterSlot::{DefaultHeader, FirstHeader};

    let base = fixture(cfb::Version::V3);
    let mut container = Container::from_bytes(&base).unwrap();
    let mut word = container.require("WordDocument").unwrap().to_vec();
    let mut table = container.require("1Table").unwrap().to_vec();
    let mut block = |index: usize, bytes: &[u8]| {
        u32_at(&mut word, 0x9a + index * 8, table.len() as u32);
        u32_at(&mut word, 0x9e + index * 8, bytes.len() as u32);
        table.extend_from_slice(bytes);
    };
    let text = "A\u{c}B!\rF\rOdd\r\rFirst\r\r\r";
    let units: Vec<_> = text.encode_utf16().collect();
    let cps = [
        0_u32,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        5,
        5,
        5,
        12,
        12,
        12,
        12,
        12,
        12,
        12,
        12,
        u32::MAX,
    ];
    let mut sed = [0; 36];
    u32_at(&mut sed, 4, 2);
    u32_at(&mut sed, 8, units.len() as u32);
    u32_at(&mut sed, 14, u32::MAX);
    u32_at(&mut sed, 26, 0xa40);
    block(6, &sed);
    block(
        11,
        &cps.into_iter()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>(),
    );
    block(31, &[0; 32]);
    let clx = Clx {
        prcs: vec![],
        pieces: vec![Piece {
            cp_start: 0,
            cp_end: units.len() as u32,
            fc: 0x840,
            compressed: false,
        }],
    };
    block(33, &clx.to_bytes());
    u32_at(&mut word, 0x50, 2);
    u32_at(&mut word, 0x54, 13);
    word[0xa40..0xa45].copy_from_slice(&[3, 0, 0x0a, 0x30, 1]);
    for (index, unit) in units.into_iter().enumerate() {
        u16_at(&mut word, 0x840 + index * 2, unit);
    }
    container.set("WordDocument", word);
    container.set("1Table", table.clone());
    let input = container.to_bytes().unwrap();
    let WriterSource::Binary(mut source) = WriterSource::from_bytes(&input).unwrap() else {
        panic!("expected binary Writer");
    };
    let sections = source.document().section_headers().unwrap();
    assert_eq!(sections.len(), 2);
    assert_eq!(sections[0].declared(DefaultHeader), Some(&(7..11)));
    assert_eq!(sections[0].for_page(true, true).0, Some(&(7..11)));
    assert!(sections[1].declared(FirstHeader).is_none());
    assert_eq!(sections[1].for_page(true, false).0, Some(&(12..18)));
    assert!(
        source
            .replace_section_header_text(1, DefaultHeader, 0..3, "New")
            .is_err()
    );
    assert!(
        source
            .replace_section_header_text(0, DefaultHeader, 4..5, "!")
            .is_err()
    );
    assert_eq!(source.to_bytes().unwrap().as_ref(), input);
    source
        .replace_section_header_text(0, DefaultHeader, 0..3, "New")
        .unwrap();
    let output = source.to_bytes().unwrap();
    let reopened = wpsio::WpsDocument::from_bytes(&output).unwrap();
    assert_eq!(reopened.text, text.replace("Odd", "New"));
    assert_eq!(reopened.section_headers().unwrap(), sections);
    assert_eq!(reopened.container.require("1Table").unwrap(), table);
}

#[test]
fn binary_list_levels_resolve_piece_selectors_and_instance_overrides() {
    let input = fixture_with_prms(
        cfb::Version::V3,
        vec![vec![0x0b, 0x46, 0xff, 0xff]],
        [0, 0, 1],
    );
    let mut container = Container::from_bytes(&input).unwrap();
    let mut word = container.require("WordDocument").unwrap().to_vec();
    let mut table = container.require("1Table").unwrap().to_vec();
    let append_level = |out: &mut Vec<u8>, start, marker, index: u8| {
        let mut level = [0; 28];
        u32_at(&mut level, 0, start);
        level[6] = 1;
        if index != 0 {
            level[7] = 3;
        }
        if index == 2 {
            level[5] = 8; // Restart only when encountering level 0.
            level[26] = 1;
        }
        level[15] = 2;
        level[24] = 3;
        level[25] = 4;
        out.extend_from_slice(&level);
        out.extend_from_slice(&[0x0f, 0x84, 0x20, 0x01]); // left indent
        out.extend_from_slice(&[0x35, 0x08, 1]); // bold label
        let template = if index == 0 {
            vec![2_u16, 0, marker]
        } else {
            vec![4_u16, 0, '.' as u16, u16::from(index), marker]
        };
        out.extend(template.into_iter().flat_map(u16::to_le_bytes));
    };

    let mut lst = [0; 30];
    u16_at(&mut lst, 0, 1);
    u32_at(&mut lst, 2, 101);
    u16_at(&mut lst, 10, 1);
    u32_at(&mut word, 0x9a + 0x49 * 8, table.len() as u32);
    u32_at(&mut word, 0x9e + 0x49 * 8, lst.len() as u32);
    table.extend_from_slice(&lst);
    for index in 0..9 {
        append_level(&mut table, 1, '.' as u16, index);
    }

    let mut lfo = vec![0; 36];
    u32_at(&mut lfo, 0, 2);
    for at in [4, 20] {
        u32_at(&mut lfo, at, 101);
        lfo[at + 12] = 1;
    }
    lfo.extend_from_slice(&[0; 4]); // first LFOData CP
    lfo.extend_from_slice(&[9, 0, 0, 0, 0x10, 0, 0, 0]);
    lfo.extend_from_slice(&[0; 4]); // second LFOData CP
    lfo.extend_from_slice(&[0, 0, 0, 0, 0x30, 0, 0, 0]);
    append_level(&mut lfo, 6, ')' as u16, 0);
    u32_at(&mut word, 0x9a + 0x4a * 8, table.len() as u32);
    u32_at(&mut word, 0x9e + 0x4a * 8, lfo.len() as u32);
    table.extend_from_slice(&lfo);
    container.set("WordDocument", word);
    container.set("1Table", table);
    let input = container.to_bytes().unwrap();
    let WriterSource::Binary(source) = WriterSource::from_bytes(&input).unwrap() else {
        panic!("expected binary Writer");
    };
    let doc = source.document();
    let numbering = doc.read_numbering().unwrap();
    let mut format = doc.resolve_formatting_at(1).unwrap();
    let selected = numbering.resolve(&format).unwrap().unwrap();
    assert_eq!(
        (selected.list_id, selected.instance, selected.level_index),
        (101, 1, 0)
    );
    assert_eq!(selected.paragraph_style, Some(1));
    assert!(selected.preserve_indent);
    assert_eq!(selected.start_override, Some(9));
    assert_eq!(selected.level.template, [0, '.' as u16]);
    assert_eq!(selected.level.number_offsets, [1]);
    assert_eq!(selected.level.paragraph[0].opcode, 0x840f);
    assert_eq!(selected.level.label[0].opcode, 0x0835);

    format.paragraph.push(wpsio::Sprm {
        opcode: 0x460b,
        operand: vec![2, 0],
    });
    let selected = numbering.resolve(&format).unwrap().unwrap();
    assert!(!selected.preserve_indent);
    assert_eq!(selected.start_override, Some(6));
    assert_eq!(selected.level.template, [0, ')' as u16]);
    format.paragraph.push(wpsio::Sprm {
        opcode: 0x260a,
        operand: vec![0x0c],
    });
    assert!(numbering.resolve(&format).unwrap().is_none());
    let mut counter = numbering.counter();
    let mut label = |instance, level| {
        let mut properties = format.clone();
        properties.paragraph.extend([
            wpsio::Sprm {
                opcode: 0x460b,
                operand: vec![instance, 0],
            },
            wpsio::Sprm {
                opcode: 0x260a,
                operand: vec![level],
            },
        ]);
        counter
            .push(&properties)
            .unwrap()
            .and_then(|label| label.text)
    };
    assert_eq!(label(1, 0).as_deref(), Some("9."));
    assert_eq!(label(1, 1).as_deref(), Some("9.1."));
    assert_eq!(label(2, 2).as_deref(), Some("9.1."));
    assert_eq!(label(2, 1).as_deref(), Some("9.2."));
    assert_eq!(label(1, 2).as_deref(), Some("9.2."));
    assert_eq!(label(2, 0).as_deref(), Some("6)"));
    assert_eq!(label(1, 2).as_deref(), Some("6.1."));
    assert_eq!(label(1, 1).as_deref(), Some("6.2."));
    assert_eq!(label(1, 0x0c), None);
    assert_eq!(label(1, 0).as_deref(), Some("7."));
    assert_eq!(source.to_bytes().unwrap().as_ref(), input);
}

#[test]
fn binary_table_styles_apply_base_band_corner_and_direct_row_layers() {
    use wpsio::{BinaryCell, BinaryRow, BinaryTable, Sprm, TableRowProperties};

    let input = fixture(cfb::Version::V3);
    let doc = wpsio::WpsDocument::from_bytes(&input).unwrap();
    let mut sheet = doc.table_block(1).unwrap().unwrap().to_vec();
    u16_at(&mut sheet, 2, 4);
    // The existing fixture ends on an odd-length StyleDefinition. Include the
    // final UPX padding in its size before appending two table-style slots.
    let last = u16::from_le_bytes(sheet[22..24].try_into().unwrap());
    if last % 2 != 0 {
        u16_at(&mut sheet, 22, last + 1);
        sheet.push(0);
    }
    let push_style = |sheet: &mut Vec<u8>, base: u16, upx: [&[u8]; 3]| {
        let mut record = vec![0; 12];
        u16_at(&mut record, 2, (base << 4) | 3);
        u16_at(&mut record, 4, 3);
        record.extend_from_slice(&[0, 0]); // Empty name terminator.
        for bytes in upx {
            record.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
            record.extend_from_slice(bytes);
            if bytes.len() % 2 != 0 {
                record.push(0);
            }
        }
        sheet.extend_from_slice(&(record.len() as u16).to_le_bytes());
        sheet.extend_from_slice(&record);
    };
    push_style(
        &mut sheet,
        0xfff,
        [
            &[0x7c, 0x34, 0, 0x88, 0x34, 1],
            &[0x05, 0x24, 1],
            &[0x36, 0x08, 1],
        ],
    );
    push_style(
        &mut sheet,
        2,
        [
            &[
                0x6a, 0xd6, 5, 0x00, 0x02, 0x7c, 0x34, 2, // Top-left corner.
                0x6a, 0xd6, 5, 0x01, 0x00, 0x7c, 0x34, 1, // First row.
                0x6a, 0xd6, 5, 0x40, 0x00, 0x7c, 0x34, 2,
            ], // First band.
            &[0x66, 0xc6, 5, 0x01, 0x00, 0x05, 0x24, 0],
            &[0x85, 0xca, 5, 0x00, 0x02, 0x36, 0x08, 0],
        ],
    );
    let mut container = doc.to_container();
    let mut word = container.require("WordDocument").unwrap().to_vec();
    let mut table_bytes = container.require("1Table").unwrap().to_vec();
    u32_at(&mut word, 0x9a + 8, table_bytes.len() as u32);
    u32_at(&mut word, 0x9e + 8, sheet.len() as u32);
    table_bytes.extend_from_slice(&sheet);
    container.set("WordDocument", word);
    container.set("1Table", table_bytes);
    let input = container.to_bytes().unwrap();
    let WriterSource::Binary(source) = WriterSource::from_bytes(&input).unwrap() else {
        panic!("expected binary Writer");
    };
    let doc = source.document();

    let cell = |index| BinaryCell {
        text: 0..1,
        mark: 1,
        edges: None,
        flags: None,
        columns: Some(index..index + 1),
        column_span: 1,
        row_span: 1,
        merged_into: None,
    };
    let row = |modifiers| BinaryRow {
        cp: 0..5,
        cells: vec![cell(0), cell(1)],
        properties: TableRowProperties {
            depth: 1,
            column_boundaries: None,
            repeat_header: None,
            cannot_split: None,
            height: None,
            modifiers,
        },
    };
    let op = |opcode, operand: &[u8]| Sprm {
        opcode,
        operand: operand.to_vec(),
    };
    let table = BinaryTable {
        cp: 0..5,
        depth: 1,
        parent: None,
        grid_edges: vec![0, 600, 1200],
        rows: vec![
            row(vec![
                op(0x563a, &[3, 0]),
                op(0x740a, &[0xff, 0xff, 0xa0, 0x04]),
                op(0x347c, &[0]),
            ]),
            row(vec![]),
            row(vec![]),
        ],
    };
    let styles = doc.read_binary_table_styles().unwrap().unwrap();
    let selected = styles.resolve_cell(&table, 0, 0).unwrap().unwrap();
    assert_eq!(selected.style_id, 3);
    let alignments = |style: &wpsio::BinaryCellStyle| {
        style
            .table
            .iter()
            .filter(|op| op.opcode == 0x347c)
            .map(|op| op.operand[0])
            .collect::<Vec<_>>()
    };
    assert_eq!(alignments(&selected), [0, 1, 2, 0]);
    assert_eq!(
        alignments(&styles.resolve_cell(&table, 0, 1).unwrap().unwrap()),
        [0, 1, 0]
    );
    assert_eq!(
        alignments(&styles.resolve_cell(&table, 1, 1).unwrap().unwrap()),
        [0, 2]
    );
    assert_eq!(
        alignments(&styles.resolve_cell(&table, 2, 1).unwrap().unwrap()),
        [0]
    );
    assert_eq!(selected.paragraph, [op(0x2405, &[1]), op(0x2405, &[0])]);
    assert_eq!(selected.character, [op(0x0836, &[1]), op(0x0836, &[0])]);
    let formatting = doc.formatting().unwrap();
    let result = formatting
        .resolve_at_with_table_style(doc, 3, &selected)
        .unwrap();
    assert_eq!(&result.character[..2], selected.character.as_slice());
    assert_eq!(source.to_bytes().unwrap().as_ref(), input);
}

#[test]
fn reads_binary_manual_break_positions_as_utf16() {
    use wpsio::page_layout::{BinaryFlowBreak, FlowBreak};

    let mut container = Container::from_bytes(&fixture(cfb::Version::V3)).unwrap();
    let mut word = container.require("WordDocument").unwrap().to_vec();
    word[0x900] = 0x0c;
    u16_at(&mut word, 0x822, 0x0e);
    container.set("WordDocument", word);
    let file = wpsio::WpsDocument::from_container(container).unwrap();

    assert_eq!(
        file.read_binary_flow_breaks().unwrap(),
        [
            BinaryFlowBreak {
                cp: 0,
                kind: FlowBreak::Page
            },
            BinaryFlowBreak {
                cp: 3,
                kind: FlowBreak::Column
            },
        ]
    );
}

#[test]
fn binary_tables_repeat_leading_headers_between_columns_and_pages() {
    use wpsio::page_layout::{
        MeasuredBlock, MeasuredBlockSection, MeasuredLine, MeasuredParagraph, MeasuredTableRow,
        PageColumns, PageMargins, paginate_blocks,
    };

    let input = fixture(cfb::Version::V3);
    let doc = wpsio::WpsDocument::from_bytes(&input).unwrap();
    let mut setup = doc.read_binary_page_sections().unwrap().remove(0).setup;
    setup.width = 20;
    setup.height = 10;
    setup.margins = PageMargins {
        left: 0,
        right: 0,
        top: 0,
        bottom: 0,
        header: 0,
        footer: 0,
        gutter: 0,
    };
    setup.columns = PageColumns::Equal { count: 2, space: 0 };

    let properties = |repeat_header, cannot_split| {
        doc.table_row_properties(&wpsio::PapxRun {
            fc_start: 0,
            fc_end: 5,
            istd: 1,
            papx: vec![
                0x17,
                0x24,
                1,
                0x04,
                0x34,
                repeat_header,
                0x66,
                0x34,
                cannot_split,
            ],
        })
        .unwrap()
        .unwrap()
    };
    let header = wpsio::BinaryRow {
        cp: 0..1,
        cells: vec![],
        properties: properties(1, 0),
    };
    let kept = wpsio::BinaryRow {
        cp: 1..2,
        cells: vec![],
        properties: properties(0, 1),
    };
    let split = wpsio::BinaryRow {
        cp: 2..3,
        cells: vec![],
        properties: properties(0, 0),
    };
    let rows = [
        MeasuredTableRow::from_binary(&header, &[2]),
        MeasuredTableRow::from_binary(&header, &[2]),
        MeasuredTableRow::from_binary(&kept, &[3, 3]),
        MeasuredTableRow::from_binary(&split, &[3, 3, 3, 3]),
        MeasuredTableRow::from_binary(&header, &[3]), // Only the leading header flags count.
    ];
    let paragraph = |height| MeasuredParagraph {
        lines: vec![MeasuredLine {
            height,
            break_before: None,
        }],
        flow: Default::default(),
        before: 0,
        after: 0,
    };
    let before = paragraph(7);
    let after = paragraph(1);
    let blocks = [
        MeasuredBlock::Paragraph(&before),
        MeasuredBlock::Table(&rows),
        MeasuredBlock::Paragraph(&after),
    ];
    let result = paginate_blocks(&[MeasuredBlockSection {
        setup: &setup,
        blocks: &blocks,
    }])
    .unwrap();
    assert_eq!(result.pages.len(), 3);
    assert_eq!(result.pages[0].lines[0].paragraph, 0);
    assert_eq!(result.pages[2].lines[0].paragraph, 2);
    assert_eq!(result.pages[2].lines[0].rect.top, 7);
    let fragments: Vec<_> = result
        .table_rows
        .iter()
        .map(|row| {
            (
                row.page,
                row.column,
                row.row,
                row.bands.clone(),
                row.repeated,
            )
        })
        .collect();
    assert_eq!(
        fragments,
        [
            (0, 1, 0, 0..1, false),
            (0, 1, 1, 0..1, false),
            (0, 1, 2, 0..2, false),
            (1, 0, 0, 0..1, true),
            (1, 0, 1, 0..1, true),
            (1, 0, 3, 0..2, false),
            (1, 1, 0, 0..1, true),
            (1, 1, 1, 0..1, true),
            (1, 1, 3, 2..4, false),
            (2, 0, 0, 0..1, true),
            (2, 0, 1, 0..1, true),
            (2, 0, 4, 0..1, false),
        ]
    );
    let merged_row = |mut row: wpsio::BinaryRow, span, origin: Option<usize>| {
        row.cells.push(wpsio::BinaryCell {
            text: 0..0,
            mark: 0,
            edges: Some((0, 100)),
            flags: None,
            columns: Some(0..1),
            column_span: 1,
            row_span: span,
            merged_into: origin.map(|row| wpsio::TableCellAddress {
                table: 0,
                row,
                cell: 0,
            }),
        });
        row
    };
    let table = wpsio::BinaryTable {
        cp: 0..5,
        depth: 1,
        parent: None,
        grid_edges: vec![0, 100],
        rows: vec![
            merged_row(header.clone(), 2, None),
            merged_row(header.clone(), 1, Some(0)),
            merged_row(kept.clone(), 3, None),
            merged_row(split.clone(), 1, Some(2)),
            merged_row(header.clone(), 1, Some(2)),
        ],
    };
    let merges = table.position_vertical_merges(&result, 0, 1).unwrap();
    assert_eq!(
        merges
            .iter()
            .map(|item| (
                item.origin.0,
                item.repeated,
                item.row_fragments.clone(),
                item.continues_from_previous,
                item.continues_on_next
            ))
            .collect::<Vec<_>>(),
        [
            (0, false, 0..2, false, false),
            (2, false, 2..3, false, true),
            (0, true, 3..5, false, false),
            (2, false, 5..6, true, true),
            (0, true, 6..8, false, false),
            (2, false, 8..9, true, true),
            (0, true, 9..11, false, false),
            (2, false, 11..12, true, false),
        ]
    );
    assert!(
        result
            .table_rows
            .iter()
            .all(|row| row.rect.bottom <= setup.height)
    );

    let oversized = [
        MeasuredTableRow::from_binary(&header, &[8]),
        MeasuredTableRow::from_binary(&kept, &[7, 7]),
    ];
    let blocks = [MeasuredBlock::Table(&oversized)];
    let result = paginate_blocks(&[MeasuredBlockSection {
        setup: &setup,
        blocks: &blocks,
    }])
    .unwrap();
    assert_eq!(result.table_rows.len(), 3);
    assert!(result.table_rows.iter().all(|row| !row.repeated));
    assert_eq!(result.table_rows[1].bands, 0..1);
    assert_eq!(result.table_rows[2].bands, 1..2);
}

#[test]
fn binary_footnotes_keep_reference_and_text_ranges_after_preserving_edit() {
    let fixture = fixture(cfb::Version::V3);
    let mut container = Container::from_bytes(&fixture).unwrap();
    let mut word = container.require("WordDocument").unwrap().to_vec();
    let mut table = container.require("1Table").unwrap().to_vec();
    let file = wpsio::WpsDocument::from_bytes(&fixture).unwrap();
    let mut clx = file.clx;
    let note_text = "\u{2}注😀\r※中\r\r";
    let header_text = "\u{3}\r\r\u{4}\r\r续\r\r\r";
    let units: Vec<_> = note_text
        .encode_utf16()
        .chain(header_text.encode_utf16())
        .chain([13])
        .collect();
    clx.pieces.push(Piece {
        cp_start: 5,
        cp_end: 5 + units.len() as u32,
        fc: 0x840,
        compressed: false,
    });
    for (index, unit) in units.iter().copied().enumerate() {
        u16_at(&mut word, 0x840 + index * 2, unit);
    }
    word[0x900] = 2;
    u32_at(&mut word, 0x50, note_text.encode_utf16().count() as u32);
    u32_at(&mut word, 0x54, header_text.encode_utf16().count() as u32);
    let mut references: Vec<_> = [0_u32, 3, u32::MAX]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    references.extend([1, 0, 0, 0]);
    let text_bounds: Vec<_> = [0_u32, 5, 8, u32::MAX]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    let mut header_bounds = [9_u32; 14];
    header_bounds[..3].copy_from_slice(&[0, 3, 6]);
    header_bounds[13] = u32::MAX;
    let header_bounds = header_bounds
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    for (index, payload) in [
        (2, references),
        (3, text_bounds),
        (11, header_bounds),
        (33, clx.to_bytes()),
    ] {
        u32_at(&mut word, 0x9a + index * 8, table.len() as u32);
        u32_at(&mut word, 0x9e + index * 8, payload.len() as u32);
        table.extend(payload);
    }
    container.set("WordDocument", word);
    container.set("1Table", table);
    let input = container.to_bytes().unwrap();
    let WriterSource::Binary(mut source) = WriterSource::from_bytes(&input).unwrap() else {
        panic!("expected binary Writer");
    };
    let notes = [
        wpsio::BinaryFootnote {
            reference_cp: 0,
            automatic: true,
            body: 5..10,
        },
        wpsio::BinaryFootnote {
            reference_cp: 3,
            automatic: false,
            body: 10..13,
        },
    ];
    assert_eq!(source.document().read_binary_footnotes().unwrap(), notes);
    let stories = wpsio::BinaryFootnoteStories {
        separator: Some(14..16),
        continuation_separator: Some(17..19),
        continuation_notice: Some(20..22),
    };
    assert_eq!(
        source.document().read_binary_footnote_stories().unwrap(),
        stories
    );
    assert_eq!(source.to_bytes().unwrap().as_ref(), input);
    assert!(source.replace_footnote_text(2, 0..1, "试").is_err());
    assert!(source.replace_footnote_text(0, 1..6, "跨越脚注界").is_err());
    assert!(source.replace_footnote_text(0, 2..3, "试").is_err()); // split surrogate
    source.replace_footnote_text(0, 1..2, "试").unwrap();

    let output = source.to_bytes().unwrap();
    let WriterSource::Binary(reopened) = WriterSource::from_bytes(&output).unwrap() else {
        panic!("expected binary Writer after editing");
    };
    assert_eq!(reopened.document().read_binary_footnotes().unwrap(), notes);
    assert_eq!(
        reopened.document().read_binary_footnote_stories().unwrap(),
        stories
    );
    assert_eq!(
        reopened.document().text,
        format!("\u{2}😀好\r\u{2}试😀\r※中\r\r{header_text}\r")
    );
    for stream in ["1Table", "WpsCustomData", "ObjectPool/WordDocument"] {
        assert_eq!(
            reopened.document().container.get(stream),
            container.get(stream)
        );
    }
}

#[test]
fn binary_endnote_edit_preserves_other_stories_and_reference_tables() {
    let fixture = fixture(cfb::Version::V3);
    let mut container = Container::from_bytes(&fixture).unwrap();
    let mut word = container.require("WordDocument").unwrap().to_vec();
    let mut table = container.require("1Table").unwrap().to_vec();
    let mut clx = wpsio::WpsDocument::from_bytes(&fixture).unwrap().clx;
    let separators = "\u{3}\r\r\u{4}\r\r续\r\r\r";
    let comment = "评\r";
    let endnotes = "\u{2}尾😀\r标记\r\r";
    let units: Vec<_> = separators
        .encode_utf16()
        .chain(comment.encode_utf16())
        .chain(endnotes.encode_utf16())
        .chain([13])
        .collect();
    clx.pieces.push(Piece {
        cp_start: 5,
        cp_end: 5 + units.len() as u32,
        fc: 0x840,
        compressed: false,
    });
    for (index, unit) in units.into_iter().enumerate() {
        u16_at(&mut word, 0x840 + index * 2, unit);
    }
    word[0x900] = 2;
    for (at, story) in [(0x54, separators), (0x5c, comment), (0x60, endnotes)] {
        u32_at(&mut word, at, story.encode_utf16().count() as u32);
    }
    let cps = |values: &[u32]| {
        values
            .iter()
            .copied()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>()
    };
    let mut references = cps(&[0, 3, u32::MAX]);
    references.extend([1, 0, 0, 0]);
    for (index, payload) in [
        (11, cps(&[0, 0, 0, 0, 3, 6, 9, 9, 9, 9, 9, 9, 9, u32::MAX])),
        (33, clx.to_bytes()),
        (46, references),
        (47, cps(&[0, 5, 8, u32::MAX])),
    ] {
        u32_at(&mut word, 0x9a + index * 8, table.len() as u32);
        u32_at(&mut word, 0x9e + index * 8, payload.len() as u32);
        table.extend(payload);
    }
    container.set("WordDocument", word);
    container.set("1Table", table);
    let input = container.to_bytes().unwrap();
    let WriterSource::Binary(mut source) = WriterSource::from_bytes(&input).unwrap() else {
        panic!("expected binary Writer");
    };
    let expected = [
        wpsio::BinaryEndnote {
            reference_cp: 0,
            automatic: true,
            body: 17..22,
        },
        wpsio::BinaryEndnote {
            reference_cp: 3,
            automatic: false,
            body: 22..25,
        },
    ];
    assert_eq!(source.document().read_binary_endnotes().unwrap(), expected);
    assert_eq!(
        source.document().read_binary_endnote_stories().unwrap(),
        wpsio::BinaryEndnoteStories {
            separator: Some(5..7),
            continuation_separator: Some(8..10),
            continuation_notice: Some(11..13),
        }
    );
    assert!(
        source
            .document()
            .read_binary_footnotes()
            .unwrap()
            .is_empty()
    );
    assert_eq!(source.to_bytes().unwrap().as_ref(), input);
    assert!(source.replace_endnote_text(0, 2..3, "末").is_err());
    assert!(source.replace_endnote_text(0, 1..6, "越界").is_err());
    source.replace_endnote_text(0, 1..2, "末").unwrap();
    let output = source.to_bytes().unwrap();
    let reopened = wpsio::WpsDocument::from_bytes(&output).unwrap();
    assert_eq!(reopened.read_binary_endnotes().unwrap(), expected);
    assert_eq!(
        reopened.text,
        format!("\u{2}😀好\r{separators}{comment}\u{2}末😀\r标记\r\r\r")
    );
    for stream in ["1Table", "WpsCustomData", "ObjectPool/WordDocument"] {
        assert_eq!(reopened.container.get(stream), container.get(stream));
    }
}

fn footnote_test_page() -> wpsio::page_layout::PageSection {
    use wpsio::page_layout::{PageColumns, PageMargins};
    let input = fixture(cfb::Version::V3);
    let doc = wpsio::WpsDocument::from_bytes(&input).unwrap();
    let mut setup = doc.read_binary_page_sections().unwrap().remove(0).setup;
    setup.width = 20;
    setup.height = 20;
    setup.margins = PageMargins {
        left: 0,
        right: 0,
        top: 0,
        bottom: 0,
        header: 0,
        footer: 0,
        gutter: 0,
    };
    setup.columns = PageColumns::Equal { count: 1, space: 0 };
    setup
}

#[test]
fn iterative_float_reflow_moves_anchors_with_the_body_and_stops_on_a_cycle() {
    use std::num::NonZeroUsize;
    use wpsio::float_layout::{
        AnchorOffset, AnchorPosition, WrapInsets, WrapMode, WrapSide, wrap_line,
    };
    use wpsio::page_layout::{
        BinaryFloatHost, BinaryFloatPlacement, FixedPageFloat, FloatReflowStop, MeasuredFloatPass,
        MeasuredLine, MeasuredParagraph, MeasuredSection, PlannedBlockFlow, paginate,
        reflow_binary_floats,
    };
    use wpsio::{BinaryAnchorStory, BinaryFloatingAnchor};

    let mut setup = footnote_test_page();
    let unit = 635;
    setup.width *= unit;
    setup.height *= unit;
    let anchor = |shape_id| BinaryFloatingAnchor {
        cp: shape_id,
        story: BinaryAnchorStory::Main,
        shape_id,
        bounds_twips: (0, 0, 5, 4),
        horizontal: AnchorPosition {
            relative_from: "column".into(),
            offset: AnchorOffset::Emu(0),
        },
        vertical: AnchorPosition {
            relative_from: "line".into(),
            offset: AnchorOffset::Emu(0),
        },
        anchor_locked: false,
        mode: WrapMode::Square,
        side: WrapSide::Both,
        distances: WrapInsets::default(),
        polygon: Vec::new(),
        behind_text: false,
        allow_overlap: false,
        layout_in_cell: false,
        stacking_order: None,
    };
    let left = anchor(1);
    let following = anchor(2);
    let mut fixed = anchor(3);
    fixed.horizontal.offset = AnchorOffset::Emu(4 * unit);
    let frame = setup.column_rectangles(true).unwrap()[0];
    let fixed = fixed.place(frame, frame, true).unwrap();
    let measure = |wraps: bool| {
        let para = |height| MeasuredParagraph {
            lines: vec![MeasuredLine {
                height,
                break_before: None,
            }],
            before: 0,
            after: 0,
            flow: Default::default(),
        };
        let paragraphs = [
            para(if wraps { 20 * unit } else { 5 * unit }),
            para(5 * unit),
        ];
        let pages = paginate(&[MeasuredSection {
            setup: &setup,
            paragraphs: &paragraphs,
        }])
        .unwrap();
        MeasuredFloatPass {
            body: PlannedBlockFlow {
                pages,
                table_rows: Vec::new(),
            },
            hosts: [0, 1]
                .map(|block| {
                    Some(BinaryFloatHost {
                        section: 0,
                        block,
                        line: 0,
                        character_x: None,
                    })
                })
                .to_vec(),
            fixed: vec![FixedPageFloat {
                page: 0,
                placed: fixed.clone(),
                allow_overlap: false,
            }],
        }
    };
    let anchors = [&left, &following];
    let limit = NonZeroUsize::new(6).unwrap();
    let layout = reflow_binary_floats(&[&setup], &anchors, measure(false), limit, |pass| {
        let available = wrap_line(0..setup.width, 4 * unit..5 * unit, &pass.page_objects[0]);
        assert_eq!(available.len(), 1);
        assert_eq!(available[0], 5 * unit..setup.width);
        Ok(measure(true))
    })
    .unwrap();
    assert_eq!((layout.stop, layout.passes), (FloatReflowStop::Stable, 3));
    assert_eq!(
        layout.layout.placements,
        [
            BinaryFloatPlacement::Placed { page: 0, object: 1 },
            BinaryFloatPlacement::Placed { page: 1, object: 0 }
        ]
    );
    assert_eq!(layout.layout.page_objects[0][1].object.top, 4 * unit);
    assert_eq!(layout.layout.page_objects[1][0].object.top, 0);
    assert_eq!(layout.layout.body.pages[1].lines[0].paragraph, 1);

    let cycle = reflow_binary_floats(&[&setup], &anchors, measure(false), limit, |pass| {
        Ok(measure(pass.body.pages.len() == 1))
    })
    .unwrap();
    assert_eq!((cycle.stop, cycle.passes), (FloatReflowStop::Cycle, 3));
    let limited = reflow_binary_floats(
        &[&setup],
        &anchors,
        measure(false),
        NonZeroUsize::MIN,
        |_| {
            panic!("the one-pass limit must not invoke remeasurement");
        },
    )
    .unwrap();
    assert_eq!(
        (limited.stop, limited.passes),
        (FloatReflowStop::PassLimit, 1)
    );
}

#[test]
fn floating_table_reflow_reanchors_continuations_and_respects_fixed_objects() {
    use std::num::NonZeroUsize;
    use wpsio::FloatingTablePosition;
    use wpsio::float_layout::{AnchorOffset, AnchorPosition, WrapInsets};
    use wpsio::page_layout::{
        AnchoredFloatingTable, BinaryFloatHost, FixedPageFloat, FloatReflowStop,
        FloatingTablePlacement, MeasuredFloatPass, MeasuredLine, MeasuredParagraph,
        MeasuredSection, MeasuredTableReflowPass, MeasuredTableRow, PlannedBlockFlow, paginate,
        reflow_binary_tables,
    };

    let setup = footnote_test_page();
    let position = FloatingTablePosition {
        horizontal: AnchorPosition {
            relative_from: "margin".into(),
            offset: AnchorOffset::Align("inside".into()),
        },
        vertical: AnchorPosition {
            relative_from: "paragraph".into(),
            offset: AnchorOffset::Emu(0),
        },
        distances: WrapInsets::default(),
        allow_overlap: false,
    };
    let rows = [
        MeasuredTableRow {
            bands: &[2],
            repeat_header: true,
            cannot_split: true,
        },
        MeasuredTableRow {
            bands: &[5, 5, 5, 5],
            repeat_header: false,
            cannot_split: false,
        },
    ];
    let tables = [AnchoredFloatingTable {
        position: &position,
        width: 4,
        rows: &rows,
    }];
    let frame = setup.column_rectangles(false).unwrap()[0];
    let fixed = position.place((4, 7), frame, frame, false).unwrap();
    let measure = |wrapped| {
        let paragraph = |height| MeasuredParagraph {
            lines: vec![MeasuredLine {
                height,
                break_before: None,
            }],
            before: 0,
            after: 0,
            flow: Default::default(),
        };
        let paragraphs = [paragraph(if wrapped { 20 } else { 3 }), paragraph(4)];
        let pages = paginate(&[MeasuredSection {
            setup: &setup,
            paragraphs: &paragraphs,
        }])
        .unwrap();
        let fixed = if wrapped {
            vec![FixedPageFloat {
                page: 1,
                placed: fixed.clone(),
                allow_overlap: false,
            }]
        } else {
            Vec::new()
        };
        MeasuredTableReflowPass {
            floats: MeasuredFloatPass {
                body: PlannedBlockFlow {
                    pages,
                    table_rows: Vec::new(),
                },
                hosts: Vec::new(),
                fixed,
            },
            table_hosts: vec![Some(BinaryFloatHost {
                section: 0,
                block: 1,
                line: 0,
                character_x: None,
            })],
        }
    };
    let plan = reflow_binary_tables(
        &[&setup],
        &[],
        &tables,
        measure(false),
        NonZeroUsize::new(5).unwrap(),
        |layout| {
            assert!(!layout.floats.page_objects[1].is_empty());
            Ok(measure(true))
        },
    )
    .unwrap();
    assert_eq!((plan.stop, plan.passes), (FloatReflowStop::Stable, 3));
    let [FloatingTablePlacement::Placed(fragments)] = plan.layout.tables.as_slice() else {
        panic!("expected placed table");
    };
    assert_eq!(fragments.len(), 2);
    assert_eq!(
        (
            fragments[0].page,
            fragments[0].wrap.object.left,
            fragments[0].wrap.object.top
        ),
        (1, 16, 7)
    );
    assert_eq!(
        (
            fragments[1].page,
            fragments[1].wrap.object.left,
            fragments[1].wrap.object.top
        ),
        (2, 0, 0)
    );
    assert_eq!(fragments[0].rows[1].bands, 0..2);
    assert!(fragments[1].rows[0].repeated);
    assert_eq!(
        (
            fragments[1].rows[1].page,
            fragments[1].rows[1].bands.clone()
        ),
        (2, 2..4)
    );
    assert!(plan.layout.floats.page_objects[0].is_empty());
    assert_eq!(plan.layout.floats.page_objects[1].len(), 2);
    assert!(plan.layout.floats.body.pages[2].lines.is_empty());

    let oversized_rows = [MeasuredTableRow {
        bands: &[21],
        ..rows[1]
    }];
    let oversized = [AnchoredFloatingTable {
        rows: &oversized_rows,
        ..tables[0]
    }];
    let plan = reflow_binary_tables(
        &[&setup],
        &[],
        &oversized,
        measure(false),
        NonZeroUsize::MIN,
        |_| {
            panic!("one-pass limit must not invoke measurement");
        },
    )
    .unwrap();
    assert_eq!(
        plan.layout.tables,
        [FloatingTablePlacement::Unplaced { page: 0 }]
    );
    assert!(plan.layout.floats.page_objects[0].is_empty());
}

#[test]
fn floating_tables_reanchor_and_wrap_each_page_with_repeated_headers() {
    use wpsio::FloatingTablePosition;
    use wpsio::float_layout::{AnchorOffset, AnchorPosition, EmuRect, WrapInsets, wrap_line};
    use wpsio::page_layout::{FloatingTableFrame, MeasuredTableRow};

    let position = FloatingTablePosition {
        horizontal: AnchorPosition {
            relative_from: "margin".into(),
            offset: AnchorOffset::Align("inside".into()),
        },
        vertical: AnchorPosition {
            relative_from: "paragraph".into(),
            offset: AnchorOffset::Emu(1),
        },
        distances: WrapInsets {
            left: 1,
            top: 2,
            right: 3,
            bottom: 2,
        },
        allow_overlap: false,
    };
    let body = EmuRect {
        left: 10,
        top: 0,
        right: 90,
        bottom: 10,
    };
    let frame = |available, odd_page| FloatingTableFrame {
        available,
        horizontal_reference: body,
        odd_page,
    };
    let frames = [
        frame(body, true),
        frame(EmuRect { bottom: 1, ..body }, false),
        frame(body, false),
        frame(body, true),
    ];
    let rows = [
        MeasuredTableRow {
            bands: &[2],
            repeat_header: true,
            cannot_split: true,
        },
        MeasuredTableRow {
            bands: &[2, 2, 2, 2],
            repeat_header: false,
            cannot_split: false,
        },
        MeasuredTableRow {
            bands: &[4, 4],
            repeat_header: false,
            cannot_split: true,
        },
    ];
    let first_ref = EmuRect { top: 3, ..body };
    let plan = position.paginate(20, &rows, &frames, first_ref).unwrap();
    assert_eq!(
        plan.iter().map(|item| item.page).collect::<Vec<_>>(),
        [0, 2, 3]
    );
    assert_eq!(
        plan.iter()
            .flat_map(|item| &item.rows)
            .map(|row| (row.page, row.row, row.bands.clone(), row.repeated))
            .collect::<Vec<_>>(),
        [
            (0, 0, 0..1, false),
            (0, 1, 0..2, false),
            (2, 0, 0..1, true),
            (2, 1, 2..4, false),
            (3, 0, 0..1, true),
            (3, 2, 0..2, false),
        ]
    );
    assert_eq!(
        plan.iter()
            .map(|item| (
                item.wrap.object.left,
                item.wrap.object.top,
                item.wrap.object.bottom
            ))
            .collect::<Vec<_>>(),
        [(10, 4, 10), (70, 0, 6), (10, 0, 10)]
    );
    assert_eq!(
        wrap_line(0..100, 5..6, std::slice::from_ref(&plan[1].wrap)),
        [0..69, 93..100]
    );
    assert!(plan.iter().all(|item| !item.allow_overlap));
    assert!(
        position
            .paginate(20, &rows, &frames[..3], first_ref)
            .is_err()
    );
}

#[test]
fn continuous_column_changes_share_page_notes_and_move_rows_that_cannot_fit() {
    use std::num::NonZeroUsize;
    use wpsio::FloatingTablePosition;
    use wpsio::float_layout::{AnchorOffset, AnchorPosition, WrapInsets};
    use wpsio::page_layout::{
        AnchoredFloatingTable, BinaryFloatHost, FloatingTablePlacement, MeasuredFloatPass,
        MeasuredTableReflowPass, reflow_binary_tables,
    };
    use wpsio::page_layout::{
        AnchoredFootnote, FlowBreak, FootnoteDecorationHeights, FootnoteLayout, MeasuredBlock,
        MeasuredBlockSection, MeasuredFootnoteAnchor, MeasuredLine, MeasuredParagraph,
        MeasuredTableRow, PageColumns, SectionStart, paginate_continuous_blocks_with_footnotes,
    };
    let mut columns = footnote_test_page();
    columns.columns = PageColumns::Equal { count: 2, space: 2 };
    let mut following = footnote_test_page();
    following.start = SectionStart::Continuous;
    let paragraph = MeasuredParagraph {
        lines: vec![
            MeasuredLine {
                height: 10,
                break_before: None,
            },
            MeasuredLine {
                height: 3,
                break_before: Some(FlowBreak::Column),
            },
        ],
        flow: Default::default(),
        before: 0,
        after: 0,
    };
    let first = [MeasuredBlock::Paragraph(&paragraph)];
    let decorations = FootnoteDecorationHeights {
        separator: 1,
        ..FootnoteDecorationHeights::default()
    };
    let notes = [
        AnchoredFootnote {
            section: 0,
            block: 0,
            anchor: MeasuredFootnoteAnchor::ParagraphLine(0),
            reference_cp: 10,
            bands: &[2],
        },
        AnchoredFootnote {
            section: 1,
            block: 0,
            anchor: MeasuredFootnoteAnchor::TableBand { row: 0, band: 0 },
            reference_cp: 20,
            bands: &[1],
        },
    ];
    let run = |height, layout, first_bands: &[i64]| {
        let bands = [height];
        let row = [MeasuredTableRow {
            bands: &bands,
            repeat_header: false,
            cannot_split: true,
        }];
        let second = [MeasuredBlock::Table(&row)];
        let sections = [
            MeasuredBlockSection {
                setup: &columns,
                blocks: &first,
            },
            MeasuredBlockSection {
                setup: &following,
                blocks: &second,
            },
        ];
        let notes = [
            AnchoredFootnote {
                bands: first_bands,
                ..notes[0]
            },
            notes[1],
        ];
        paginate_continuous_blocks_with_footnotes(&sections, &notes, decorations, layout).unwrap()
    };
    let shared = run(4, FootnoteLayout::PageBottom, &[2]);
    assert_eq!(shared.plan.body.pages.len(), 1);
    let row = &shared.plan.body.table_rows[0];
    assert_eq!(
        (
            row.page,
            row.section,
            row.rect.top,
            row.rect.bottom,
            row.rect.right
        ),
        (0, 1, 10, 14, 20)
    );
    assert_eq!(shared.decorations.len(), 1);
    assert_eq!(shared.decorations[0].rect.top, 16);
    assert!(
        shared
            .plan
            .footnotes
            .iter()
            .all(|note| (note.page, note.rect.left, note.rect.right) == (0, 0, 20))
    );

    let fixed = shared.fixed_footnote_areas();
    assert_eq!(fixed.len(), 1);
    assert_eq!(
        (fixed[0].placed.object.top, fixed[0].placed.object.bottom),
        (16, 20)
    );
    let position = FloatingTablePosition {
        horizontal: AnchorPosition {
            relative_from: "margin".into(),
            offset: AnchorOffset::Emu(0),
        },
        vertical: AnchorPosition {
            relative_from: "margin".into(),
            offset: AnchorOffset::Emu(15),
        },
        distances: WrapInsets::default(),
        allow_overlap: true,
    };
    let floating = [AnchoredFloatingTable {
        position: &position,
        width: 4,
        rows: &[MeasuredTableRow {
            bands: &[4],
            repeat_header: false,
            cannot_split: true,
        }],
    }];
    let combined = reflow_binary_tables(
        &[&columns, &following],
        &[],
        &floating,
        MeasuredTableReflowPass {
            floats: MeasuredFloatPass {
                body: shared.plan.body,
                hosts: Vec::new(),
                fixed,
            },
            table_hosts: vec![Some(BinaryFloatHost {
                section: 0,
                block: 0,
                line: 0,
                character_x: None,
            })],
        },
        NonZeroUsize::MIN,
        |_| panic!("one pass"),
    )
    .unwrap();
    let [FloatingTablePlacement::Placed(fragments)] = combined.layout.tables.as_slice() else {
        panic!("the floating table should advance beyond the footnote area");
    };
    assert_eq!(fragments[0].page, 1);

    let moved = run(8, FootnoteLayout::PageBottom, &[2]);
    assert_eq!(moved.plan.body.pages.len(), 2);
    assert_eq!(moved.plan.body.table_rows[0].page, 1);
    assert_eq!(moved.plan.body.table_rows[0].rect.top, 0);
    assert_eq!(moved.plan.footnotes[1].page, 1);
    assert_eq!(
        run(4, FootnoteLayout::BeneathText, &[2]).decorations[0]
            .rect
            .top,
        14
    );
    let by_column = run(4, FootnoteLayout::ColumnBottom, &[2]);
    assert_eq!(by_column.plan.body.pages.len(), 1);
    assert_eq!(by_column.plan.body.table_rows[0].rect.top, 13);
    assert_eq!(
        by_column
            .plan
            .footnotes
            .iter()
            .map(|note| (
                note.reference_cp,
                note.page,
                note.rect.right,
                note.rect.top,
                note.rect.bottom
            ))
            .collect::<Vec<_>>(),
        [(10, 0, 9, 11, 13), (20, 0, 20, 19, 20)]
    );
    assert_eq!(by_column.fixed_footnote_areas().len(), 2);
    let continued = run(4, FootnoteLayout::ColumnBottom, &[2, 8]);
    assert_eq!(continued.plan.body.pages.len(), 1);
    assert_eq!(continued.plan.body.table_rows[0].rect.top, 13);
    assert_eq!(continued.plan.footnotes[1].bands, 1..2);
    assert_eq!(
        (
            continued.plan.footnotes[1].rect.left,
            continued.plan.footnotes[1].rect.bottom
        ),
        (11, 13)
    );

    let deferred = run(4, FootnoteLayout::ColumnBottom, &[2, 11, 11]);
    assert_eq!(deferred.plan.body.table_rows[0].page, 2);
    assert_eq!(deferred.plan.footnotes[2].bands, 2..3);
    assert_eq!(
        (
            deferred.plan.footnotes[2].page,
            deferred.plan.footnotes[2].rect.right
        ),
        (1, 9)
    );
}

#[test]
fn source_column_tail_reshapes_from_the_split_cp_and_obeys_widow_control() {
    use wpsio::page_layout::{
        ColumnTailLine, ColumnTailParagraph, ColumnWidth, PageColumns, balance_source_column_tail,
    };
    let mut setup = footnote_test_page();
    setup.right_to_left = true;
    setup.columns = PageColumns::Custom(vec![
        ColumnWidth {
            width: 6,
            space_after: 2,
        },
        ColumnWidth {
            width: 12,
            space_after: 0,
        },
    ]);
    let mut paragraphs = [ColumnTailParagraph {
        source: 20..32,
        flow: Default::default(),
        before: 0,
        after: 0,
        has_manual_break: false,
    }];
    let measure = |_, suffix: std::ops::Range<u32>, width: i64| {
        Ok(ColumnTailLine {
            end: (suffix.start + (width / 3) as u32).min(suffix.end),
            height: 3,
        })
    };
    let result = balance_source_column_tail(&setup, true, 1, &paragraphs, measure)
        .unwrap()
        .unwrap();
    assert_eq!(result.bottom, 7);
    assert_eq!(
        result
            .lines
            .iter()
            .map(|line| (line.source.clone(), line.column, line.rect.left))
            .collect::<Vec<_>>(),
        [
            (20..22, 0, 14),
            (22..24, 0, 14),
            (24..28, 1, 0),
            (28..32, 1, 0)
        ]
    );
    paragraphs[0].source.end = 26;
    assert!(
        balance_source_column_tail(&setup, true, 14, &paragraphs, measure)
            .unwrap()
            .is_none()
    );
    paragraphs[0].flow.widow_control = false;
    assert!(
        balance_source_column_tail(&setup, true, 14, &paragraphs, measure)
            .unwrap()
            .is_some()
    );
    paragraphs[0].flow.keep_lines = true;
    assert!(
        balance_source_column_tail(&setup, true, 14, &paragraphs, measure)
            .unwrap()
            .is_none()
    );
    paragraphs[0].has_manual_break = true;
    assert!(
        balance_source_column_tail(&setup, true, 1, &paragraphs, |_, _, _| panic!(
            "explicit break"
        ))
        .unwrap()
        .is_none()
    );
}

#[test]
fn unequal_column_tail_uses_each_widths_line_measurements_and_keep_rules() {
    use wpsio::page_layout::{
        ColumnWidth, FlowBreak, MeasuredLine, MeasuredParagraph, PageColumns, balance_column_tail,
    };
    let mut setup = footnote_test_page();
    setup.right_to_left = true;
    setup.columns = PageColumns::Custom(vec![
        ColumnWidth {
            width: 6,
            space_after: 2,
        },
        ColumnWidth {
            width: 12,
            space_after: 0,
        },
    ]);
    let paragraph = |lines| MeasuredParagraph {
        lines: vec![
            MeasuredLine {
                height: 2,
                break_before: None
            };
            lines
        ],
        flow: Default::default(),
        before: 0,
        after: 0,
    };
    let mut narrow = vec![paragraph(3); 3];
    let mut wide = vec![paragraph(1); 3];
    let plan = balance_column_tail(&setup, true, 3, &[&narrow, &wide])
        .unwrap()
        .unwrap();
    assert_eq!(plan.bottom, 9);
    assert_eq!(
        plan.lines
            .iter()
            .map(|line| (line.paragraph, line.column, line.rect.left, line.rect.right))
            .collect::<Vec<_>>(),
        [
            (0, 0, 14, 20),
            (0, 0, 14, 20),
            (0, 0, 14, 20),
            (1, 1, 0, 12),
            (2, 1, 0, 12)
        ]
    );

    narrow[0].flow.keep_with_next = true;
    wide[0].flow.keep_with_next = true;
    let kept = balance_column_tail(&setup, true, 3, &[&narrow, &wide])
        .unwrap()
        .unwrap();
    assert_eq!(kept.bottom, 15);
    assert_eq!(kept.lines[5].column, 0);
    assert_eq!(kept.lines[6].column, 1);
    assert!(
        balance_column_tail(&setup, true, 10, &[&narrow, &wide])
            .unwrap()
            .is_none()
    );
    wide[2].lines[0].break_before = Some(FlowBreak::Column);
    assert!(
        balance_column_tail(&setup, true, 3, &[&narrow, &wide])
            .unwrap()
            .is_none()
    );
    assert!(balance_column_tail(&setup, true, 3, &[&narrow, &wide[..2]]).is_err());
}

#[test]
fn continuous_column_balancing_respects_widows_and_uses_only_the_section_tail() {
    use wpsio::page_layout::{
        MeasuredLine, MeasuredParagraph, MeasuredSection, PageColumns, SectionStart,
        paginate_balanced_columns,
    };
    let mut columns = footnote_test_page();
    columns.width = 60;
    columns.columns = PageColumns::Equal { count: 3, space: 3 };
    columns.right_to_left = true;
    let mut next = columns.clone();
    next.start = SectionStart::Continuous;
    next.columns = PageColumns::Equal { count: 1, space: 0 };
    let line = MeasuredLine {
        height: 2,
        break_before: None,
    };
    let paragraphs = [MeasuredParagraph {
        lines: vec![line; 39],
        flow: Default::default(),
        before: 0,
        after: 1,
    }];
    let following = [MeasuredParagraph {
        lines: vec![line],
        flow: Default::default(),
        before: 1,
        after: 0,
    }];
    let plan = paginate_balanced_columns(&[
        MeasuredSection {
            setup: &columns,
            paragraphs: &paragraphs,
        },
        MeasuredSection {
            setup: &next,
            paragraphs: &following,
        },
    ])
    .unwrap();
    assert_eq!(plan.len(), 2);
    assert_eq!(plan[0].lines.len(), 30);
    let tail = &plan[1].lines;
    assert_eq!(tail.len(), 10);
    assert_eq!(
        tail[..9].iter().map(|line| line.column).collect::<Vec<_>>(),
        [0, 0, 0, 1, 1, 1, 2, 2, 2]
    );
    assert!(tail[0].rect.left > tail[3].rect.left && tail[3].rect.left > tail[6].rect.left);
    assert_eq!(
        (tail[9].rect.left, tail[9].rect.top, tail[9].rect.right),
        (0, 8, 60)
    );
}

#[test]
fn continuous_column_balancing_preserves_keep_chains_and_manual_breaks() {
    use wpsio::page_layout::{
        FlowBreak, MeasuredLine, MeasuredParagraph, MeasuredSection, PageColumns, PageFlow,
        SectionStart, paginate, paginate_balanced_columns,
    };
    let mut columns = footnote_test_page();
    columns.columns = PageColumns::Equal { count: 2, space: 0 };
    let mut next = columns.clone();
    next.start = SectionStart::Continuous;
    let paragraph = MeasuredParagraph {
        lines: vec![MeasuredLine {
            height: 3,
            break_before: None,
        }],
        flow: PageFlow::default(),
        before: 0,
        after: 0,
    };
    let mut paragraphs = vec![paragraph.clone(); 5];
    paragraphs[1].flow.keep_with_next = true;
    paragraphs[2].flow.keep_with_next = true;
    let following = [paragraph];
    let plan = paginate_balanced_columns(&[
        MeasuredSection {
            setup: &columns,
            paragraphs: &paragraphs,
        },
        MeasuredSection {
            setup: &next,
            paragraphs: &following,
        },
    ])
    .unwrap();
    assert_eq!(
        plan[0].lines[..5]
            .iter()
            .map(|line| line.column)
            .collect::<Vec<_>>(),
        [0, 0, 0, 0, 1]
    );
    assert_eq!(plan[0].lines[5].rect.top, 12);

    paragraphs[2].lines[0].break_before = Some(FlowBreak::Column);
    let sections = [
        MeasuredSection {
            setup: &columns,
            paragraphs: &paragraphs,
        },
        MeasuredSection {
            setup: &next,
            paragraphs: &following,
        },
    ];
    assert_eq!(
        paginate_balanced_columns(&sections).unwrap(),
        paginate(&sections).unwrap()
    );
}

#[test]
fn page_footnote_reflow_reserves_space_before_the_first_column() {
    use wpsio::page_layout::{
        AnchoredFootnote, FlowBreak, FootnoteDecorationHeights, MeasuredBlock,
        MeasuredBlockSection, MeasuredFootnoteAnchor, MeasuredLine, MeasuredParagraph,
        MeasuredTableRow, PageColumns, PageFlow, paginate_blocks_with_footnote_decorations,
        paginate_blocks_with_page_footnote_reflow,
    };
    let mut setup = footnote_test_page();
    setup.columns = PageColumns::Equal { count: 2, space: 2 };
    let body = MeasuredParagraph {
        lines: [5, 5, 4, 4]
            .map(|height| MeasuredLine {
                height,
                break_before: None,
            })
            .to_vec(),
        flow: PageFlow {
            widow_control: true,
            ..PageFlow::default()
        },
        before: 0,
        after: 0,
    };
    let rows = [MeasuredTableRow {
        bands: &[2],
        repeat_header: false,
        cannot_split: true,
    }];
    let blocks = [MeasuredBlock::Paragraph(&body), MeasuredBlock::Table(&rows)];
    let sections = [MeasuredBlockSection {
        setup: &setup,
        blocks: &blocks,
    }];
    let note = AnchoredFootnote {
        section: 0,
        block: 1,
        anchor: MeasuredFootnoteAnchor::TableBand { row: 0, band: 0 },
        reference_cp: 5,
        bands: &[8],
    };
    let decorations = FootnoteDecorationHeights {
        separator: 1,
        ..FootnoteDecorationHeights::default()
    };
    let baseline =
        paginate_blocks_with_footnote_decorations(&sections, &[note], decorations).unwrap();
    assert_eq!(baseline.plan.footnotes[0].page, 1);
    let fixed =
        paginate_blocks_with_page_footnote_reflow(&sections, &[note], decorations, 3).unwrap();
    assert_eq!(fixed.plan.footnotes[0].page, 0);
    assert_eq!(fixed.plan.body.pages.len(), 1);
    assert_eq!(
        fixed.plan.body.pages[0]
            .lines
            .iter()
            .map(|line| (line.column, line.rect.bottom))
            .collect::<Vec<_>>(),
        [(0, 5), (0, 10), (1, 4), (1, 8)]
    );
    assert_eq!(fixed.plan.body.table_rows[0].rect.bottom, 10);
    assert_eq!(fixed.decorations[0].rect.top, 11);
    assert_eq!(
        paginate_blocks_with_page_footnote_reflow(&sections, &[note], decorations, 0).unwrap(),
        baseline
    );

    let kept = MeasuredParagraph {
        flow: PageFlow {
            keep_lines: true,
            ..body.flow
        },
        ..body.clone()
    };
    let blocks = [MeasuredBlock::Paragraph(&kept), MeasuredBlock::Table(&rows)];
    let sections = [MeasuredBlockSection {
        setup: &setup,
        blocks: &blocks,
    }];
    let result =
        paginate_blocks_with_page_footnote_reflow(&sections, &[note], decorations, 3).unwrap();
    assert_eq!(result, baseline);

    let manual = MeasuredParagraph {
        lines: vec![MeasuredLine {
            height: 2,
            break_before: Some(FlowBreak::Column),
        }],
        ..body.clone()
    };
    let blocks = [
        MeasuredBlock::Paragraph(&body),
        MeasuredBlock::Paragraph(&manual),
    ];
    let sections = [MeasuredBlockSection {
        setup: &setup,
        blocks: &blocks,
    }];
    let note = AnchoredFootnote {
        anchor: MeasuredFootnoteAnchor::ParagraphLine(0),
        ..note
    };
    let baseline =
        paginate_blocks_with_footnote_decorations(&sections, &[note], decorations).unwrap();
    assert_eq!(baseline.plan.footnotes[0].page, 1);
    assert_eq!(
        paginate_blocks_with_page_footnote_reflow(&sections, &[note], decorations, 3).unwrap(),
        baseline
    );
}

#[test]
fn column_bottom_footnote_continues_in_reading_order_across_columns_and_pages() {
    use wpsio::page_layout::{
        AnchoredFootnote, FlowBreak, FootnoteDecorationHeights, FootnoteDecorationKind,
        FootnoteLayout, MeasuredBlock, MeasuredBlockSection, MeasuredFootnoteAnchor, MeasuredLine,
        MeasuredParagraph, PageColumns, paginate_blocks_with_footnote_layout,
    };
    let mut setup = footnote_test_page();
    setup.columns = PageColumns::Equal { count: 2, space: 2 };
    setup.right_to_left = true;
    let paragraph = |height, break_before| MeasuredParagraph {
        lines: vec![MeasuredLine {
            height,
            break_before,
        }],
        flow: Default::default(),
        before: 0,
        after: 0,
    };
    let first = paragraph(12, None);
    let second = paragraph(5, Some(FlowBreak::Column));
    let third = paragraph(1, Some(FlowBreak::Page));
    let blocks = [&first, &second, &third].map(MeasuredBlock::Paragraph);
    let note = AnchoredFootnote {
        section: 0,
        block: 0,
        anchor: MeasuredFootnoteAnchor::ParagraphLine(0),
        reference_cp: 9,
        bands: &[3, 11, 10],
    };
    let heights = FootnoteDecorationHeights {
        separator: 2,
        continuation_separator: 1,
        continuation_notice: 2,
    };
    let output = paginate_blocks_with_footnote_layout(
        &[MeasuredBlockSection {
            setup: &setup,
            blocks: &blocks,
        }],
        &[note],
        heights,
        FootnoteLayout::ColumnBottom,
    )
    .unwrap();
    assert_eq!(output.plan.body.pages.len(), 2);
    assert_eq!(output.plan.body.pages[0].lines[1].column, 1);
    assert_eq!(
        output
            .plan
            .footnotes
            .iter()
            .map(|item| (
                item.page,
                item.bands.clone(),
                item.rect.left,
                item.rect.right,
                item.rect.top,
                item.rect.bottom
            ))
            .collect::<Vec<_>>(),
        [
            (0, 0..1, 11, 20, 15, 18),
            (0, 1..2, 0, 9, 7, 18),
            (1, 2..3, 11, 20, 10, 20)
        ],
    );
    assert_eq!(
        output
            .decorations
            .iter()
            .map(|item| (item.page, item.kind, item.rect.left, item.rect.top))
            .collect::<Vec<_>>(),
        [
            (0, FootnoteDecorationKind::Separator, 11, 13),
            (0, FootnoteDecorationKind::ContinuationNotice, 11, 18),
            (0, FootnoteDecorationKind::ContinuationSeparator, 0, 6),
            (0, FootnoteDecorationKind::ContinuationNotice, 0, 18),
            (1, FootnoteDecorationKind::ContinuationSeparator, 11, 9),
        ],
    );
}

#[test]
fn multicolumn_footnotes_share_a_page_and_move_a_conflicting_table_reference() {
    use wpsio::page_layout::{
        AnchoredFootnote, FlowBreak, FootnoteDecorationHeights, FootnoteLayout, MeasuredBlock,
        MeasuredBlockSection, MeasuredFootnoteAnchor, MeasuredLine, MeasuredParagraph,
        MeasuredTableRow, PageColumns, paginate_blocks_with_anchored_footnotes,
        paginate_blocks_with_footnote_layout,
    };
    let mut setup = footnote_test_page();
    setup.columns = PageColumns::Equal { count: 2, space: 2 };
    let paragraph = |height, break_before| MeasuredParagraph {
        lines: vec![MeasuredLine {
            height,
            break_before,
        }],
        flow: Default::default(),
        before: 0,
        after: 0,
    };
    let first = MeasuredParagraph {
        after: 1,
        ..paragraph(12, None)
    };
    let second = paragraph(2, Some(FlowBreak::Column));
    let table = [MeasuredTableRow {
        bands: &[2],
        repeat_header: false,
        cannot_split: true,
    }];
    let blocks = [
        MeasuredBlock::Paragraph(&first),
        MeasuredBlock::Paragraph(&second),
        MeasuredBlock::Table(&table),
    ];
    let sections = [MeasuredBlockSection {
        setup: &setup,
        blocks: &blocks,
    }];
    let notes = [
        AnchoredFootnote {
            section: 0,
            block: 1,
            anchor: MeasuredFootnoteAnchor::ParagraphLine(0),
            reference_cp: 44,
            bands: &[3],
        },
        AnchoredFootnote {
            section: 0,
            block: 2,
            anchor: MeasuredFootnoteAnchor::TableBand { row: 0, band: 0 },
            reference_cp: 55,
            bands: &[4],
        },
    ];
    let plan = paginate_blocks_with_anchored_footnotes(&sections, &notes, 2, 1).unwrap();
    assert_eq!(plan.body.pages.len(), 2);
    assert_eq!(plan.body.pages[0].lines[1].column, 1);
    assert_eq!(
        (plan.body.table_rows[0].page, plan.body.table_rows[0].column),
        (1, 0)
    );
    assert_eq!(
        plan.footnotes
            .iter()
            .map(|note| (
                note.reference_cp,
                note.page,
                note.rect.left,
                note.rect.right,
                note.rect.top
            ))
            .collect::<Vec<_>>(),
        [(44, 0, 0, 20, 17), (55, 1, 0, 20, 16)]
    );
    let columns = paginate_blocks_with_footnote_layout(
        &sections,
        &notes,
        FootnoteDecorationHeights {
            separator: 2,
            continuation_separator: 1,
            continuation_notice: 0,
        },
        FootnoteLayout::ColumnBottom,
    )
    .unwrap();
    assert_eq!(columns.plan.body.pages.len(), 1);
    assert_eq!(columns.plan.body.table_rows[0].column, 1);
    assert_eq!(
        columns
            .plan
            .footnotes
            .iter()
            .map(|note| (note.page, note.rect.left, note.rect.right, note.rect.top))
            .collect::<Vec<_>>(),
        [(0, 11, 20, 13), (0, 11, 20, 16)]
    );
    assert_eq!(columns.decorations.len(), 1);

    let beneath = paginate_blocks_with_footnote_layout(
        &sections,
        &notes[..1],
        FootnoteDecorationHeights {
            separator: 2,
            continuation_separator: 1,
            continuation_notice: 0,
        },
        FootnoteLayout::BeneathText,
    )
    .unwrap();
    assert_eq!(beneath.plan.body.pages.len(), 1);
    assert_eq!(
        (
            beneath.decorations[0].rect.top,
            beneath.decorations[0].rect.bottom
        ),
        (12, 14)
    );
    assert_eq!(
        (
            beneath.plan.footnotes[0].rect.top,
            beneath.plan.footnotes[0].rect.bottom
        ),
        (14, 17)
    );
}

#[test]
fn multicolumn_continuation_reserves_a_common_band_on_mirrored_pages() {
    use wpsio::page_layout::{
        AnchoredFootnote, FlowBreak, FootnoteDecorationHeights, FootnoteDecorationKind,
        MeasuredBlock, MeasuredBlockSection, MeasuredFootnoteAnchor, MeasuredLine,
        MeasuredParagraph, PageColumns, paginate_blocks_with_footnote_decorations,
    };
    let mut setup = footnote_test_page();
    setup.width = 25;
    setup.margins.left = 2;
    setup.margins.right = 3;
    setup.mirrored_margins = true;
    setup.right_to_left = true;
    setup.columns = PageColumns::Equal { count: 2, space: 2 };
    let paragraph = |height, break_before| MeasuredParagraph {
        lines: vec![MeasuredLine {
            height,
            break_before,
        }],
        flow: Default::default(),
        before: 0,
        after: 0,
    };
    let first = paragraph(11, None);
    let second = paragraph(11, Some(FlowBreak::Column));
    let third = paragraph(2, None);
    let fourth = paragraph(2, Some(FlowBreak::Column));
    let blocks = [&first, &second, &third, &fourth].map(MeasuredBlock::Paragraph);
    let sections = [MeasuredBlockSection {
        setup: &setup,
        blocks: &blocks,
    }];
    let note = AnchoredFootnote {
        section: 0,
        block: 0,
        anchor: MeasuredFootnoteAnchor::ParagraphLine(0),
        reference_cp: 32,
        bands: &[4, 10, 7],
    };
    let heights = FootnoteDecorationHeights {
        separator: 2,
        continuation_separator: 1,
        continuation_notice: 2,
    };
    let layout = paginate_blocks_with_footnote_decorations(&sections, &[note], heights).unwrap();
    assert_eq!(layout.plan.body.pages.len(), 2);
    assert_eq!(layout.plan.footnotes[0].bands, 0..1);
    assert_eq!(layout.plan.footnotes[1].bands, 1..3);
    assert_eq!(
        layout
            .decorations
            .iter()
            .map(|item| (
                item.page,
                item.kind,
                item.rect.left,
                item.rect.right,
                item.rect.top
            ))
            .collect::<Vec<_>>(),
        [
            (0, FootnoteDecorationKind::Separator, 2, 22, 12),
            (0, FootnoteDecorationKind::ContinuationNotice, 2, 22, 18),
            (1, FootnoteDecorationKind::ContinuationSeparator, 3, 23, 2),
        ]
    );
    for (page, separator) in [
        (&layout.plan.body.pages[0], 12),
        (&layout.plan.body.pages[1], 2),
    ] {
        assert_eq!(
            page.lines
                .iter()
                .map(|line| line.column)
                .collect::<Vec<_>>(),
            [0, 1]
        );
        assert!(page.lines.iter().all(|line| line.rect.bottom <= separator));
    }
}

#[test]
fn measured_footnotes_move_with_references_and_reduce_space_for_tables() {
    use wpsio::page_layout::{
        MeasuredBlock, MeasuredBlockSection, MeasuredFootnote, MeasuredLine, MeasuredParagraph,
        MeasuredTableRow, paginate_blocks, paginate_blocks_with_footnotes,
    };

    let setup = footnote_test_page();
    let paragraph = |height| MeasuredParagraph {
        lines: vec![MeasuredLine {
            height,
            break_before: None,
        }],
        flow: Default::default(),
        before: 0,
        after: 0,
    };
    let first = paragraph(6);
    let anchor = paragraph(8);
    let tail = paragraph(4);
    let rows = [MeasuredTableRow {
        bands: &[8],
        repeat_header: false,
        cannot_split: true,
    }];
    let blocks = [
        MeasuredBlock::Paragraph(&first),
        MeasuredBlock::Paragraph(&anchor),
        MeasuredBlock::Table(&rows),
        MeasuredBlock::Paragraph(&tail),
    ];
    let sections = [MeasuredBlockSection {
        setup: &setup,
        blocks: &blocks,
    }];
    let note = MeasuredFootnote {
        section: 0,
        block: 1,
        line: 0,
        reference_cp: 3,
        height: 4,
    };
    let notes = [
        note,
        MeasuredFootnote {
            reference_cp: 0,
            height: 5,
            ..note
        },
    ];
    let layout = paginate_blocks_with_footnotes(&sections, &notes, 2).unwrap();
    assert_eq!(layout.body.pages.len(), 3);
    assert_eq!(layout.body.pages[0].lines[0].paragraph, 0);
    assert_eq!(layout.body.pages[1].lines[0].paragraph, 1);
    assert_eq!(layout.body.pages[2].lines[0].paragraph, 3);
    assert_eq!(layout.body.table_rows[0].page, 2);
    assert_eq!(
        layout
            .footnotes
            .iter()
            .map(|note| (
                note.page,
                note.reference_cp,
                note.rect.top,
                note.rect.bottom
            ))
            .collect::<Vec<_>>(),
        [(1, 0, 11, 16), (1, 3, 16, 20)]
    );
    assert_eq!(
        paginate_blocks_with_footnotes(&sections, &[], 2)
            .unwrap()
            .body,
        paginate_blocks(&sections).unwrap()
    );
    assert!(
        paginate_blocks_with_footnotes(&sections, &[MeasuredFootnote { height: 11, ..note }], 2)
            .is_err()
    );
    assert!(
        paginate_blocks_with_footnotes(&sections, &[MeasuredFootnote { block: 2, ..note }], 2)
            .is_err()
    );
    assert!(paginate_blocks_with_footnotes(&sections, &[note, note], 2).is_err());
}

#[test]
fn long_notes_continue_before_later_notes_and_reserve_space_for_inline_tables() {
    use wpsio::page_layout::{
        MeasuredBlock, MeasuredBlockSection, MeasuredFootnoteBands, MeasuredLine,
        MeasuredParagraph, MeasuredTableRow, paginate_blocks_with_footnote_bands,
    };

    let setup = footnote_test_page();
    let anchor = MeasuredParagraph {
        lines: vec![MeasuredLine {
            height: 8,
            break_before: None,
        }],
        flow: Default::default(),
        before: 0,
        after: 0,
    };
    let rows = [MeasuredTableRow {
        bands: &[7],
        repeat_header: false,
        cannot_split: true,
    }];
    let blocks = [
        MeasuredBlock::Paragraph(&anchor),
        MeasuredBlock::Table(&rows),
    ];
    let sections = [MeasuredBlockSection {
        setup: &setup,
        blocks: &blocks,
    }];
    let note = MeasuredFootnoteBands {
        section: 0,
        block: 0,
        line: 0,
        reference_cp: 3,
        bands: &[4, 5, 10, 8, 6],
    };
    let later = MeasuredFootnoteBands {
        reference_cp: 7,
        bands: &[3, 2],
        ..note
    };
    let plan = paginate_blocks_with_footnote_bands(&sections, &[later, note], 2, 3).unwrap();
    assert_eq!(plan.body.pages.len(), 4);
    assert_eq!(plan.body.pages[0].lines.len(), 1);
    assert!(
        plan.body.pages[1..]
            .iter()
            .all(|page| page.lines.is_empty())
    );
    assert_eq!(plan.body.table_rows[0].page, 3);
    assert_eq!(
        plan.footnotes
            .iter()
            .map(|f| (
                f.page,
                f.reference_cp,
                f.bands.clone(),
                f.rect.top,
                f.rect.bottom,
            ))
            .collect::<Vec<_>>(),
        [
            (0, 3, 0..1, 13, 17),
            (0, 7, 0..1, 17, 20),
            (1, 3, 1..3, 5, 20),
            (2, 3, 3..5, 4, 18),
            (2, 7, 1..2, 18, 20),
        ]
    );

    let blocks = [MeasuredBlock::Paragraph(&anchor)];
    let sections = [MeasuredBlockSection {
        setup: &setup,
        blocks: &blocks,
    }];
    let note = MeasuredFootnoteBands {
        bands: &[2, 4, 8],
        ..note
    };
    let tail = paginate_blocks_with_footnote_bands(&sections, &[note], 2, 3).unwrap();
    assert_eq!(tail.body.pages.len(), 2);
    assert_eq!(tail.footnotes[0].bands, 0..2);
    assert_eq!(tail.footnotes[1].bands, 2..3);
    assert!(tail.body.pages[1].lines.is_empty());
    let too_tall = MeasuredFootnoteBands {
        bands: &[2, 18],
        ..note
    };
    assert!(paginate_blocks_with_footnote_bands(&sections, &[too_tall], 2, 3).is_err());
}

#[test]
fn table_footnotes_follow_their_bands_and_repeat_headers_only_as_rows() {
    use wpsio::page_layout::{
        AnchoredFootnote, MeasuredBlock, MeasuredBlockSection, MeasuredFootnoteAnchor::TableBand,
        MeasuredTableRow, paginate_blocks_with_anchored_footnotes,
    };

    let setup = footnote_test_page();
    let rows = [
        MeasuredTableRow {
            bands: &[3],
            repeat_header: true,
            cannot_split: true,
        },
        MeasuredTableRow {
            bands: &[7, 7],
            repeat_header: false,
            cannot_split: false,
        },
        MeasuredTableRow {
            bands: &[8],
            repeat_header: false,
            cannot_split: true,
        },
    ];
    let blocks = [MeasuredBlock::Table(&rows)];
    let sections = [MeasuredBlockSection {
        setup: &setup,
        blocks: &blocks,
    }];
    let header = AnchoredFootnote {
        section: 0,
        block: 0,
        anchor: TableBand { row: 0, band: 0 },
        reference_cp: 3,
        bands: &[2],
    };
    let body = AnchoredFootnote {
        anchor: TableBand { row: 1, band: 1 },
        reference_cp: 20,
        bands: &[4, 8],
        ..header
    };
    let last = AnchoredFootnote {
        anchor: TableBand { row: 2, band: 0 },
        reference_cp: 40,
        bands: &[3],
        ..header
    };
    let plan =
        paginate_blocks_with_anchored_footnotes(&sections, &[last, header, body], 2, 3).unwrap();
    assert_eq!(plan.body.pages.len(), 4);
    assert_eq!(
        plan.body
            .table_rows
            .iter()
            .map(|row| (row.page, row.row, row.bands.clone(), row.repeated))
            .collect::<Vec<_>>(),
        [
            (0, 0, 0..1, false),
            (0, 1, 0..1, false),
            (1, 0, 0..1, true),
            (1, 1, 1..2, false),
            (3, 0, 0..1, true),
            (3, 2, 0..1, false)
        ]
    );
    assert_eq!(
        plan.footnotes
            .iter()
            .map(|note| (note.page, note.reference_cp, note.bands.clone()))
            .collect::<Vec<_>>(),
        [(0, 3, 0..1), (1, 20, 0..1), (2, 20, 1..2), (3, 40, 0..1)]
    );
    assert!(plan.footnotes.iter().all(|note| {
        plan.body
            .table_rows
            .iter()
            .all(|row| row.page != note.page || row.rect.bottom + 2 <= note.rect.top)
    }));
    assert!(
        paginate_blocks_with_anchored_footnotes(
            &sections,
            &[AnchoredFootnote {
                bands: &[18],
                ..body
            }],
            2,
            3,
        )
        .is_err()
    );
    assert!(
        paginate_blocks_with_anchored_footnotes(
            &sections,
            &[AnchoredFootnote {
                anchor: TableBand { row: 3, band: 0 },
                ..last
            }],
            2,
            3,
        )
        .is_err()
    );
}

#[test]
fn continuation_notices_budget_each_page_and_do_not_appear_after_the_last_band() {
    use wpsio::page_layout::{
        AnchoredFootnote, FootnoteDecorationHeights, FootnoteDecorationKind, MeasuredBlock,
        MeasuredBlockSection, MeasuredFootnoteAnchor, MeasuredLine, MeasuredParagraph,
        MeasuredTableRow, paginate_blocks_with_footnote_decorations,
    };

    let setup = footnote_test_page();
    let paragraph = |height| MeasuredParagraph {
        lines: vec![MeasuredLine {
            height,
            break_before: None,
        }],
        flow: Default::default(),
        before: 0,
        after: 0,
    };
    let anchor = paragraph(8);
    let rows = [MeasuredTableRow {
        bands: &[5],
        repeat_header: false,
        cannot_split: true,
    }];
    let blocks = [
        MeasuredBlock::Paragraph(&anchor),
        MeasuredBlock::Table(&rows),
    ];
    let sections = [MeasuredBlockSection {
        setup: &setup,
        blocks: &blocks,
    }];
    let note = AnchoredFootnote {
        section: 0,
        block: 0,
        anchor: MeasuredFootnoteAnchor::ParagraphLine(0),
        reference_cp: 3,
        bands: &[4, 6, 5, 8, 5],
    };
    let heights = FootnoteDecorationHeights {
        separator: 2,
        continuation_separator: 3,
        continuation_notice: 2,
    };
    let layout = paginate_blocks_with_footnote_decorations(&sections, &[note], heights).unwrap();
    assert_eq!(layout.plan.body.pages.len(), 4);
    assert_eq!(layout.plan.body.table_rows[0].page, 3);
    assert_eq!(
        layout
            .plan
            .footnotes
            .iter()
            .map(|note| (
                note.page,
                note.bands.clone(),
                note.rect.top,
                note.rect.bottom
            ))
            .collect::<Vec<_>>(),
        [(0, 0..1, 14, 18), (1, 1..3, 7, 18), (2, 3..5, 7, 20)],
    );
    use FootnoteDecorationKind::{ContinuationNotice, ContinuationSeparator, Separator};
    assert_eq!(
        layout
            .decorations
            .iter()
            .map(|item| (item.page, item.kind, item.rect.top, item.rect.bottom))
            .collect::<Vec<_>>(),
        [
            (0, Separator, 12, 14),
            (0, ContinuationNotice, 18, 20),
            (1, ContinuationSeparator, 4, 7),
            (1, ContinuationNotice, 18, 20),
            (2, ContinuationSeparator, 4, 7)
        ],
    );

    let oversized = AnchoredFootnote {
        bands: &[4, 16, 2],
        ..note
    };
    let error =
        paginate_blocks_with_footnote_decorations(&sections, &[oversized], heights).unwrap_err();
    assert!(error.to_string().contains("continuation band exceeds"));

    let anchor = paragraph(13);
    let blocks = [MeasuredBlock::Paragraph(&anchor)];
    let sections = [MeasuredBlockSection {
        setup: &setup,
        blocks: &blocks,
    }];
    let short = AnchoredFootnote {
        bands: &[4, 1],
        ..note
    };
    let heights = FootnoteDecorationHeights {
        continuation_notice: 6,
        ..heights
    };
    let layout = paginate_blocks_with_footnote_decorations(&sections, &[short], heights).unwrap();
    assert_eq!(layout.plan.body.pages.len(), 1);
    assert_eq!(layout.plan.footnotes[0].bands, 0..2);
    assert_eq!(layout.decorations.len(), 1);
    assert_eq!(layout.decorations[0].kind, Separator);

    let rows = [
        MeasuredTableRow {
            bands: &[8],
            repeat_header: false,
            cannot_split: true,
        },
        MeasuredTableRow {
            bands: &[6],
            repeat_header: false,
            cannot_split: true,
        },
    ];
    let blocks = [MeasuredBlock::Table(&rows)];
    let sections = [MeasuredBlockSection {
        setup: &setup,
        blocks: &blocks,
    }];
    let in_table = AnchoredFootnote {
        anchor: MeasuredFootnoteAnchor::TableBand { row: 1, band: 0 },
        bands: &[4, 10],
        ..note
    };
    let heights = FootnoteDecorationHeights {
        continuation_notice: 2,
        ..heights
    };
    let layout =
        paginate_blocks_with_footnote_decorations(&sections, &[in_table], heights).unwrap();
    assert_eq!(layout.plan.body.table_rows[1].page, 1);
    assert_eq!(layout.plan.footnotes[0].page, 1);
    assert!(
        layout
            .decorations
            .iter()
            .any(|item| item.page == 1 && item.kind == ContinuationNotice)
    );
}

#[test]
fn binary_east_asian_properties_expose_document_rules_and_double_line_style() {
    let input = fixture(cfb::Version::V3);
    let mut container = Container::from_bytes(&input).unwrap();
    let mut word = container.require("WordDocument").unwrap().to_vec();
    let mut table = container.require("1Table").unwrap().to_vec();
    let mut dop = vec![0; 500];
    u16_at(&mut dop, 90, (2 << 7) | (2 << 3));
    u16_at(&mut dop, 92, 1);
    u16_at(&mut dop, 94, 1);
    u16_at(&mut dop, 96, '文' as u16);
    u16_at(&mut dop, 298, '（' as u16);
    u32_at(&mut word, 0x9a + 31 * 8, table.len() as u32);
    u32_at(&mut word, 0x9e + 31 * 8, dop.len() as u32);
    table.extend(dop);
    container.set("WordDocument", word);
    container.set("1Table", table);
    let input = container.to_bytes().unwrap();
    let WriterSource::Binary(writer) = WriterSource::from_bytes(&input).unwrap() else {
        panic!("expected binary Writer");
    };
    let rules = writer.document().read_binary_kinsoku().unwrap().unwrap();
    assert_eq!(
        (
            rules.language,
            rules.prohibited_start.as_str(),
            rules.prohibited_end.as_str()
        ),
        ("zh-CN", "文", "（")
    );
    assert_eq!(writer.to_bytes().unwrap().as_ref(), input);
    let formatting = wpsio::BinaryFormatting {
        paragraph_style: 0,
        character_style: None,
        paragraph: wpsio::sprm::parse(&[0x33, 0x24, 0]).unwrap(),
        character: wpsio::sprm::parse(&[0x78, 0xca, 6, 0x02, 0x03, 0x78, 0x56, 0x34, 0x12])
            .unwrap(),
    };
    assert!(!formatting.kinsoku_enabled());
    let layout = formatting.complex_text();
    assert!(layout.combine);
    assert_eq!(layout.combine_brackets.as_deref(), Some("angle"));
    assert_eq!(layout.combine_id.as_deref(), Some("305419896"));
}

#[test]
fn binary_drop_cap_changes_only_existing_inline_or_external_operands() {
    use wpsio::{BinaryDropCap, DropCapPosition, WpsDocument};

    fn drop_cap_fixture(external: bool, omit_vertical: bool) -> Vec<u8> {
        let input = fixture(cfb::Version::V3);
        let mut container = Container::from_bytes(&input).unwrap();
        let mut word = container.require("WordDocument").unwrap().to_vec();
        let mut properties = vec![
            0x2c, 0x44, 0x11, 0xa5, // in text, two lines, preserved reserved bits
            0x2f, 0x84, 12, 0, // horizontal distance
        ];
        if !omit_vertical {
            properties.extend_from_slice(&[0x2e, 0x84, 6, 0]);
        }
        let mut inline = properties.clone();
        if external {
            let mut data = (properties.len() as u16).to_le_bytes().to_vec();
            data.append(&mut properties);
            container.set("Data", data);
            inline = vec![0x46, 0x66, 0, 0, 0, 0];
        }
        let page = &mut word[9 * 512..10 * 512];
        page[8] = 240;
        page[480..511].fill(0);
        page[481] = ((inline.len() + 2) / 2) as u8;
        page[482..484].copy_from_slice(&1u16.to_le_bytes());
        page[484..484 + inline.len()].copy_from_slice(&inline);
        container.set("WordDocument", word);
        container.to_bytes().unwrap()
    }

    let original = BinaryDropCap {
        position: DropCapPosition::InText,
        lines_to_drop: 2,
        horizontal_distance_twips: 12,
        vertical_distance_twips: 6,
    };
    let updated = BinaryDropCap {
        position: DropCapPosition::InMargin,
        lines_to_drop: 4,
        horizontal_distance_twips: 16,
        vertical_distance_twips: 8,
    };
    let read_cap = |doc: &WpsDocument| doc.resolve_formatting_at(4).unwrap().drop_cap().unwrap();

    for external in [false, true] {
        let input = drop_cap_fixture(external, false);
        let WriterSource::Binary(mut writer) = WriterSource::from_bytes(&input).unwrap() else {
            panic!("expected binary Writer fixture");
        };
        assert_eq!(read_cap(writer.document()), Some(original));
        assert!(writer.set_drop_cap(3, updated).is_err());
        assert_eq!(writer.to_bytes().unwrap().as_ref(), input);
        writer.set_drop_cap(4, original).unwrap();
        assert_eq!(writer.to_bytes().unwrap().as_ref(), input);

        writer.set_drop_cap(4, updated).unwrap();
        let output = writer.to_bytes().unwrap();
        assert_eq!(input.len(), output.len());
        assert_eq!(
            input
                .iter()
                .zip(output.iter())
                .filter(|(old, new)| old != new)
                .count(),
            3
        );
        let after = WpsDocument::from_bytes(&output).unwrap();
        assert_eq!(read_cap(&after), Some(updated));
        let preserved = after.resolve_formatting_at(4).unwrap().paragraph;
        let dcs = preserved.iter().find(|op| op.opcode == 0x442c).unwrap();
        assert_eq!(dcs.operand, [0x22, 0xa5]);
    }

    let input = drop_cap_fixture(false, true);
    let WriterSource::Binary(mut writer) = WriterSource::from_bytes(&input).unwrap() else {
        panic!("expected binary Writer fixture");
    };
    assert!(writer.set_drop_cap(4, updated).is_err());
    assert_eq!(writer.to_bytes().unwrap().as_ref(), input);
}

#[test]
fn binary_field_positions_follow_utf16_before_and_inside_nested_fields() {
    use wpsio::fld::{FIELD_BEGIN, extract_fields};

    let text = "😀\u{13} OUTER 🀄\u{13} PAGE \u{14}7\u{15}\u{14}显示\u{15}";
    let starts: Vec<_> = text
        .encode_utf16()
        .enumerate()
        .filter_map(|(cp, unit)| (unit == FIELD_BEGIN as u16).then_some(cp))
        .collect();
    assert_eq!(starts, [2, 12]);
    let fields = extract_fields(text);
    assert_eq!(fields.iter().map(|field| field.cp).collect::<Vec<_>>(), starts);
    assert_eq!(fields[0].instruction, " OUTER 🀄");
    assert_eq!(fields[0].result, "显示");
    assert_eq!(fields[1].instruction, " PAGE ");
    assert_eq!(fields[1].result, "7");
}

#[test]
fn binary_page_number_in_dash_keeps_both_delimiters_and_spaces() {
    let section = wpsio::layout::SectionLayout {
        cp: 0..1,
        sepx_offset: None,
        modifiers: vec![wpsio::Sprm {
            opcode: 0x300e,
            operand: vec![0x39],
        }],
    };
    assert_eq!(section.binary_page_number_label(1).as_deref(), Some("- 1 -"));
    assert_eq!(
        section.binary_page_number_label(123).as_deref(),
        Some("- 123 -")
    );
}

#[test]
fn document_without_comments_returns_an_empty_list() {
    let bytes = fixture(cfb::Version::V3);
    let WriterSource::Binary(writer) = WriterSource::from_bytes(&bytes).unwrap() else {
        panic!("expected binary fixture");
    };
    assert!(writer.document().read_binary_comments().unwrap().is_empty());
    assert_eq!(writer.to_bytes().unwrap().as_ref(), bytes);
}

#[test]
fn document_without_textbox_stories_has_no_textboxes() {
    let bytes = fixture(cfb::Version::V3);
    let WriterSource::Binary(writer) = WriterSource::from_bytes(&bytes).unwrap() else {
        panic!("expected binary fixture");
    };
    assert!(writer.document().read_binary_textboxes().unwrap().is_empty());
}

#[test]
fn binary_section_direction_is_preserved_and_not_paginated_as_horizontal() {
    use wpsio::page_layout::{
        MeasuredBlockSection, MeasuredSection, SectionStart, paginate,
        paginate_balanced_columns, paginate_blocks,
    };
    use wpsio::WpsError;

    let base = fixture(cfb::Version::V3);
    let WriterSource::Binary(original) = WriterSource::from_bytes(&base).unwrap() else {
        panic!("expected binary Writer");
    };
    let base_sections = original.document().read_binary_page_sections().unwrap();
    let horizontal = &base_sections[0].setup;

    for (raw, expected) in [
        (1_u16, "msotxfl:0x0001"),
        (0, "lrTb"),
        (4, "lrTb"),
        (2, "msotxfl:0x0002"),
        (3, "msotxfl:0x0003"),
        (5, "msotxfl:0x0005"),
        (0xf123, "msotxfl:0xf123"),
    ] {
        let mut container = Container::from_bytes(&base).unwrap();
        let mut word = container.require("WordDocument").unwrap().to_vec();
        u16_at(&mut word, 0xa00, 15);
        word[0xa0a..0xa0d].copy_from_slice(&[9, 0x30, 0]); // continuous
        word[0xa0d..0xa0f].copy_from_slice(&[0x33, 0x50]);
        word[0xa0f..0xa11].copy_from_slice(&raw.to_le_bytes());
        container.set("WordDocument", word);
        let bytes = container.to_bytes().unwrap();
        let WriterSource::Binary(source) = WriterSource::from_bytes(&bytes).unwrap() else {
            panic!("expected binary Writer");
        };
        let sections = source.document().read_binary_page_sections().unwrap();
        let section = &sections[0];
        assert_eq!(section.text_flow, Some(raw));
        assert_eq!(section.setup.start, SectionStart::Continuous);
        assert!(!section.setup.column_rectangles(true).unwrap().is_empty());
        let measured = [
            MeasuredSection { setup: horizontal, paragraphs: &[] },
            MeasuredSection { setup: &section.setup, paragraphs: &[] },
        ];
        let blocks = [
            MeasuredBlockSection { setup: horizontal, blocks: &[] },
            MeasuredBlockSection { setup: &section.setup, blocks: &[] },
        ];
        if matches!(raw, 0 | 4) {
            assert_eq!(paginate(&measured).unwrap().len(), 1);
            assert_eq!(paginate_blocks(&blocks).unwrap().pages.len(), 1);
        } else {
            assert!(matches!(paginate(&measured), Err(WpsError::Unsupported(_))));
            assert!(matches!(paginate_balanced_columns(&measured), Err(WpsError::Unsupported(_))));
            assert!(matches!(paginate_blocks(&blocks), Err(WpsError::Unsupported(_))));
        }
        assert_eq!(section.setup.text_direction.as_deref(), Some(expected));
        assert_eq!(source.to_bytes().unwrap().as_ref(), bytes);
    }
}

#[test]
fn binary_writer_accepts_only_the_wps_difat_tail_and_keeps_original_bytes() {
    const END: u32 = 0xfffffffe;
    const FREE: u32 = 0xffffffff;
    fn read_word(b: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
    }

    // Add an inert stream to a valid Writer container, large enough for an
    // external DIFAT (512-byte CFB v3 sectors). No external fixture needed.
    let bytes = fixture(cfb::Version::V3);
    let mut compound = cfb::CompoundFile::open(Cursor::new(bytes)).unwrap();
    compound.create_stream("InertPadding").unwrap().write_all(&vec![0x53; 8 * 1024 * 1024]).unwrap();
    compound.flush().unwrap();
    let mut bytes = compound.into_inner().into_inner();
    assert_eq!(read_word(&bytes, 72), 1);
    let difat = (read_word(&bytes, 68) as usize + 1) * 512;
    let first_unused = difat + (read_word(&bytes, 44) as usize - 109) * 4;
    assert_eq!(read_word(&bytes, first_unused), FREE);
    assert_eq!(read_word(&bytes, difat + 508), END);
    assert!(cfb::CompoundFile::open(Cursor::new(&bytes)).is_ok());
    u32_at(&mut bytes, first_unused, END);
    u32_at(&mut bytes, difat + 508, FREE);

    assert!(cfb::CompoundFile::open(Cursor::new(&bytes)).is_err());
    let WriterSource::Binary(mut source) = WriterSource::from_bytes(&bytes).unwrap() else {
        panic!("expected binary Writer");
    };
    assert_eq!(source.document().text, "€😀好\r");
    assert!(source.read_binary_equation_references().unwrap().is_empty());
    assert_eq!(source.to_bytes().unwrap().as_ref(), bytes);
    source.replace_text_range(3..4, "字").unwrap();
    assert!(matches!(source.to_bytes(), Err(wpsio::WpsError::Write(_))));
    assert_eq!(read_word(&bytes, first_unused), END);
    assert_eq!(read_word(&bytes, difat + 508), FREE);

    let first_difat = read_word(&bytes, 68);
    let first_fat = read_word(&bytes, 76);
    let fat_for_first = read_word(&bytes, 76 + (first_fat as usize / 128) * 4);
    let first_fat_marker = (fat_for_first as usize + 1) * 512 + first_fat as usize % 128 * 4;
    for (at, invalid) in [
        (first_unused - 4, END),      // terminator displaces an active FAT ID
        (first_unused + 4, 0),        // extra, not padding
        (difat + 508, first_difat),   // cycle
        (difat, first_fat),           // duplicate allocation sector
        (difat, first_difat),         // overlapping FAT / DIFAT
        (difat, 0x7fff_ffff),         // out of range
        (first_fat_marker, FREE),     // broken FAT identity
    ] {
        let previous = read_word(&bytes, at);
        u32_at(&mut bytes, at, invalid);
        assert!(WriterSource::from_bytes(&bytes).is_err(), "accepted mutation at {at}");
        u32_at(&mut bytes, at, previous);
    }
}

#[test]
fn binary_line_spacing_writer_validates_scope_and_keeps_the_exact_flag() {
    use wpsio::BinaryLineSpacing::{AtLeast, Exact, Multiple};

    fn line_fixture(
        body_len: u32,
        prior_mark: Option<u16>,
        repeated: bool,
        bad_flag: bool,
        piece_override: bool,
        external: bool,
    ) -> Vec<u8> {
        let data = [0x12, 0x64, 0x98, 0xfe, 1, 0]; // Exact 360, flag 1.
        let input = if piece_override {
            fixture_with_prms(
                cfb::Version::V3,
                vec![vec![0x12, 0x64, 120, 0, 0, 0]],
                [0, 0, 1],
            )
        } else {
            fixture(cfb::Version::V3)
        };
        let mut container = Container::from_bytes(&input).unwrap();
        let mut word = container.require("WordDocument").unwrap().to_vec();
        u32_at(&mut word, 0x4c, body_len);
        if let Some(mark) = prior_mark {
            u16_at(&mut word, 0x822, mark);
        }
        let mut direct = data.to_vec();
        if repeated {
            direct.extend(data);
        }
        if bad_flag {
            direct[4] = 2;
        }
        let mut stored = direct.clone();
        if external {
            let mut stream = (direct.len() as u16).to_le_bytes().to_vec();
            stream.extend(direct);
            container.set("Data", stream);
            stored = vec![0x46, 0x66, 0, 0, 0, 0];
        }
        let page = &mut word[9 * 512..10 * 512];
        u32_at(page, 4, 0x826); // CP 4 ends at this physical offset.
        page[8] = 240;
        page[480..511].fill(0);
        page[481] = ((stored.len() + 2) / 2) as u8;
        u16_at(page, 482, 1);
        page[484..484 + stored.len()].copy_from_slice(&stored);
        container.set("WordDocument", word);
        container.to_bytes().unwrap()
    }

    for external in [false, true] {
        let input = line_fixture(5, None, false, false, false, external);
        let WriterSource::Binary(mut w) = WriterSource::from_bytes(&input).unwrap() else {
            panic!("expected binary Writer");
        };
        assert_eq!(
            w.document()
                .resolve_formatting_at(4)
                .unwrap()
                .line_spacing()
                .unwrap(),
            Some(Exact(360))
        );
        for (cp, rule) in [
            (3, AtLeast(400)),
            (u32::MAX, Multiple(240)),
            (4, Exact(0)),
            (4, Exact(31681)),
            (4, AtLeast(u16::MAX)),
            (4, Multiple(31681)),
        ] {
            assert!(w.set_paragraph_line_spacing(cp, rule).is_err());
            assert_eq!(w.to_bytes().unwrap().as_ref(), input);
        }
        w.set_paragraph_line_spacing(4, Exact(359)).unwrap();
        let changed = w.to_bytes().unwrap();
        assert_eq!(input.len(), changed.len());
        assert_eq!(
            input
                .iter()
                .zip(changed.iter())
                .filter(|(x, y)| x != y)
                .count(),
            1,
            "exact spacing retains its legal stored flag"
        );
        let WriterSource::Binary(mut w) = WriterSource::from_bytes(&changed).unwrap() else {
            panic!("expected binary Writer");
        };
        for rule in [
            Exact(359),
            AtLeast(0),
            AtLeast(31680),
            Multiple(31680),
            Multiple(0),
        ] {
            w.set_paragraph_line_spacing(4, rule).unwrap();
            assert_eq!(
                w.document()
                    .resolve_formatting_at(4)
                    .unwrap()
                    .line_spacing()
                    .unwrap(),
                Some(rule)
            );
        }
        // Last transition to max and back intentionally leaves the flag 1, as in the input.
        w.set_paragraph_line_spacing(4, Exact(31680)).unwrap();
        w.set_paragraph_line_spacing(4, Exact(360)).unwrap();
        assert_eq!(w.to_bytes().unwrap().as_ref(), input);
    }

    for original in [
        fixture(cfb::Version::V3),
        line_fixture(4, None, false, false, false, false),
        line_fixture(5, Some(13), false, false, false, false),
        line_fixture(5, Some(7), false, false, false, false),
        line_fixture(5, None, true, false, false, false),
        line_fixture(5, None, false, true, false, false),
        line_fixture(5, None, false, false, true, false),
    ] {
        let WriterSource::Binary(mut w) = WriterSource::from_bytes(&original).unwrap() else {
            panic!("expected binary Writer");
        };
        assert!(w.set_paragraph_line_spacing(4, Multiple(362)).is_err());
        assert_eq!(w.to_bytes().unwrap().as_ref(), original);
    }
}
