//! Optional integration checks against a public native WPS footer shape.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{env, fs, path::Path};

use wpsio::{
    HeaderFooterSlot, WpsDocument,
    float_layout::EmuRect,
    page_layout::{HeaderFloatHost, PlannedPage},
};

#[test]
#[ignore = "requires the native yantai-03.wps sample in WPSIO_NATIVE_SAMPLES"]
fn native_footer_shape_is_reused_on_each_page_with_its_measured_host() {
    let directory = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    let bytes = fs::read(Path::new(&directory).join("yantai-03.wps")).unwrap();
    let document = WpsDocument::from_bytes(&bytes).unwrap();
    let sections = document.read_binary_page_sections().unwrap();
    let setup = &sections[0].setup;
    let pages = [4, 5].map(|number| PlannedPage {
        section: 0,
        number,
        width: setup.width,
        height: setup.height,
        lines: Vec::new(),
    });
    let instances = document.read_binary_page_header_floats(&pages).unwrap();
    assert_eq!(
        instances
            .iter()
            .map(|shape| (
                shape.page,
                shape.slot,
                shape.anchor.shape_id,
                shape.anchor.cp
            ))
            .collect::<Vec<_>>(),
        [
            (0, HeaderFooterSlot::DefaultFooter, 2049, 497),
            (1, HeaderFooterSlot::DefaultFooter, 2049, 497),
        ]
    );
    for instance in instances {
        assert_eq!(instance.source, 497..499);
        assert!(instance.place(setup, None).unwrap().is_none());
        let body = setup
            .column_rectangles(instance.page.is_multiple_of(2))
            .unwrap()[0];
        let paragraph = EmuRect {
            top: setup.height - setup.margins.footer,
            bottom: setup.height - setup.margins.footer + 200,
            ..body
        };
        let host = HeaderFloatHost {
            paragraph: Some(paragraph),
            ..HeaderFloatHost::default()
        };
        let actual = instance.place(setup, Some(host)).unwrap().unwrap();
        assert_eq!(actual.page, instance.page);
        assert_eq!(
            actual.placed,
            instance
                .anchor
                .place(body, paragraph, instance.page.is_multiple_of(2))
                .unwrap()
        );
    }
}

#[test]
#[ignore = "requires the pinned native Huangshi typography sample"]
fn native_huangshi_page_field_in_an_outside_footer_shape() {
    use wpsio::{BinaryTextboxStory, WriterSource, float_layout::AnchorOffset};

    let directory = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    let bytes = fs::read(Path::new(&directory).join("huangshi-typography.wps")).unwrap();
    let WriterSource::Binary(source) = WriterSource::from_bytes(&bytes).unwrap() else {
        unreachable!("expected native binary WPS");
    };
    let document = source.document();
    let headers = document.section_headers().unwrap();
    assert_eq!(headers.len(), 1);
    assert!(!headers[0].different_even_pages && !headers[0].different_first_page);
    assert_eq!(headers[0].declared(HeaderFooterSlot::DefaultFooter), Some(&(2921..2943)));
    assert_eq!(headers[0].declared(HeaderFooterSlot::EvenFooter), None);

    let page_sections = document.read_binary_page_sections().unwrap();
    let setup = &page_sections[0].setup;
    assert_eq!(setup.page_number_format.as_deref(), Some("numberInDash"));
    let planned: Vec<_> = (1..=6)
        .map(|number| PlannedPage {
            section: 0,
            number,
            width: setup.width,
            height: setup.height,
            lines: vec![],
        })
        .collect();
    let floats = document.read_binary_page_header_floats(&planned).unwrap();
    let page_fields: Vec<_> = floats.iter().filter(|shape| shape.anchor.shape_id == 2051).collect();
    assert_eq!(page_fields.len(), 6);
    for (index, shape) in page_fields.iter().enumerate() {
        assert_eq!(shape.page, index);
        assert_eq!(shape.slot, HeaderFooterSlot::DefaultFooter);
        assert_eq!(shape.anchor.cp, 2921);
        assert_eq!(shape.anchor.horizontal.relative_from, "margin");
        assert_eq!(shape.anchor.horizontal.offset, AnchorOffset::Align("outside".into()));
    }

    let boxes = document.read_binary_textboxes().unwrap();
    assert_eq!(boxes.len(), 1);
    let textbox = &boxes[0];
    assert_eq!(textbox.story, BinaryTextboxStory::Header);
    assert_eq!(textbox.shape_id, 2051);
    assert_eq!(textbox.body, 2945..2977);
    let units: Vec<_> = document.text.encode_utf16().collect();
    let text = String::from_utf16(&units[textbox.body.start as usize..textbox.body.end as usize]).unwrap();
    let spans = wpsio::fld::extract_field_spans(&text);
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].field, 0..30);
    assert_eq!(spans[0].instruction, 1..23);
    assert_eq!(spans[0].result, Some(24..29));
    let result_cp = textbox.body.start + u32::try_from(spans[0].result.as_ref().unwrap().start).unwrap();
    assert_eq!(result_cp, 2969);
    let formatting = document.formatting().unwrap();
    for cp in result_cp..result_cp + 5 {
        let run = formatting.resolve_at(document, cp).unwrap();
        let size = run.character.iter().rev().find_map(|op| match op.attribute() {
            Some(wpsio::sprm::CharAttr::FontSize(points)) => Some(points),
            _ => None,
        });
        assert_eq!(size, Some(14.0));
    }
    let fields = wpsio::fld::extract_fields(&text);
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].cp, 0);
    assert!(fields[0].instruction.split_whitespace().eq(["PAGE", r"\*", "MERGEFORMAT"]));
    assert_eq!(fields[0].result, "- 1 -");
    let section = &document.layout_sections().unwrap()[0];
    assert_eq!(section.binary_page_number_label(1).as_deref(), Some(fields[0].result.as_str()));
    assert_eq!(section.binary_page_number_label(6).as_deref(), Some("- 6 -"));
    assert_eq!(source.to_bytes().unwrap().as_ref(), bytes);
}

#[test]
#[ignore = "requires the pinned native Huangshi typography sample"]
fn native_huangshi_publisher_keeps_both_indent_units_and_literal_spaces() {
    use wpsio::{BinaryParagraphAlignment, WriterSource, sprm::ParaAttr};

    let directory = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    let bytes = fs::read(Path::new(&directory).join("huangshi-typography.wps")).unwrap();
    let WriterSource::Binary(source) = WriterSource::from_bytes(&bytes).unwrap() else {
        unreachable!("expected native binary WPS");
    };
    let document = source.document();
    let units: Vec<_> = document.text.encode_utf16().collect();
    assert_eq!(
        String::from_utf16(&units[2925..2943]).unwrap(),
        "\u{0008}X黄石市人民政府发布     \r\r",
    );
    let formatting = document.formatting().unwrap();
    assert_eq!(
        formatting.resolve_paragraph_alignment_at(document, 2927).unwrap(),
        Some(BinaryParagraphAlignment::End),
    );
    let publisher = formatting.resolve_at(document, 2927).unwrap();
    let records: Vec<_> = publisher
        .paragraph
        .iter()
        .filter(|op| matches!(op.opcode, 0x4456 | 0x4457 | 0x840f | 0x8411 | 0x845e | 0x8460))
        .map(|op| (op.opcode, op.paragraph_attribute().unwrap()))
        .collect();
    assert_eq!(
        records,
        [
            (0x4456, ParaAttr::IndentLeftChars(2280)),
            (0x840f, ParaAttr::IndentLeft(4788)),
            (0x845e, ParaAttr::IndentLeft(4788)),
            (0x4457, ParaAttr::IndentFirstChars(2000)),
            (0x8411, ParaAttr::IndentFirst(6400)),
            (0x8460, ParaAttr::IndentFirst(6400)),
        ],
    );
    assert_eq!(source.to_bytes().unwrap().as_ref(), bytes);
}
