#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use wpsio::{OoxmlWriter, Zip, ZipEntry};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const STYLES: &str = "word/styles.xml";
const DOCUMENT: &str = "word/document.xml";
const VENDOR: &str = "wps/workspace.xml";

fn package(styles: Vec<u8>, signed: bool) -> Vec<u8> {
    let signature = if signed {
        r#"<Default Extension="sigs" ContentType="application/vnd.openxmlformats-package.digital-signature-origin"/>"#
    } else {
        ""
    };
    let manifest = format!(
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>{signature}</Types>"#
    );
    let document = format!(
        r#"<w:document xmlns:w="{W}" xmlns:v="urn:vendor"><w:body><w:tbl><w:tr><w:trPr><w:tblHeader w:val="0"/></w:trPr><w:tc><w:tcPr><w:gridSpan w:val="2"/><v:custom v:keep="yes"/></w:tcPr><w:p/></w:tc></w:tr></w:tbl><w:sectPr><w:pgMar w:left="1440"/></w:sectPr></w:body></w:document>"#
    );
    let zip = Zip {
        entries: [
            ("[Content_Types].xml", manifest.into_bytes()),
            (STYLES, styles),
            (DOCUMENT, document.into_bytes()),
            (VENDOR, b"keep extension data".to_vec()),
            ("word/media/image.bin", (0..=255).collect()),
        ]
        .into_iter()
        .map(|(name, bytes)| ZipEntry {
            name: name.into(),
            bytes,
            directory: false,
        })
        .collect(),
    };
    zip.to_bytes()
}

fn styles() -> String {
    format!(
        r#"<w:styles xmlns:w="{W}" xmlns:x="urn:unmapped"><!-- keep this --><w:style w:type="paragraph" w:styleId="标题一"><w:basedOn w:val="Normal"/><w:rPr><w:sz w:val="28"/><x:extension value="two  spaces"/></w:rPr></w:style></w:styles>"#
    )
}

#[test]
fn local_edits_cover_named_style_table_and_section() {
    let input = package(styles().into_bytes(), false);
    let mut writer = OoxmlWriter::from_bytes(&input).unwrap();
    assert_eq!(writer.to_bytes().unwrap(), input);
    assert!(writer.part_names().any(|name| name == VENDOR));
    let original_content = writer.read_part(DOCUMENT).unwrap().into_owned();
    let original_style = writer.read_part(STYLES).unwrap().into_owned();

    writer
        .edit_xml_element(
            STYLES,
            |n| n.has_tag_name((W, "sz")),
            |s| s.replace("28", "36"),
        )
        .unwrap();
    writer
        .edit_xml_element(
            DOCUMENT,
            |n| n.has_tag_name((W, "tblHeader")),
            |s| s.replace("\"0\"", "\"1\""),
        )
        .unwrap();
    writer
        .edit_xml_element(
            DOCUMENT,
            |n| n.has_tag_name((W, "pgMar")),
            |s| s.replace("1440", "900"),
        )
        .unwrap();
    assert!(
        writer
            .edit_xml_element(DOCUMENT, |_| true, str::to_owned)
            .is_err()
    );
    assert!(
        writer
            .edit_xml_element(
                DOCUMENT,
                |n| n.has_tag_name((W, "pgMar")),
                |_| "<bad".into()
            )
            .is_err()
    );

    let bytes = writer.to_bytes().unwrap();
    let reopened = OoxmlWriter::from_bytes(&bytes).unwrap();
    assert_eq!(
        reopened.read_part(DOCUMENT).unwrap().as_ref(),
        String::from_utf8(original_content)
            .unwrap()
            .replace("tblHeader w:val=\"0\"", "tblHeader w:val=\"1\"")
            .replace("1440", "900")
            .as_bytes()
    );
    assert_eq!(
        reopened.read_part(STYLES).unwrap().as_ref(),
        String::from_utf8(original_style)
            .unwrap()
            .replace("28", "36")
            .as_bytes()
    );
    let untouched_local = |data: &[u8], name: &str| {
        let marker = [0x50, 0x4b, 3, 4];
        let end_marker = [0x50, 0x4b, 1, 2];
        let start = data
            .windows(marker.len())
            .enumerate()
            .find_map(|(offset, bytes)| {
                (bytes == marker && data[offset + 30..].starts_with(name.as_bytes()))
                    .then_some(offset)
            })
            .unwrap();
        let end = data[start + 4..]
            .windows(4)
            .position(|bytes| bytes == marker || bytes == end_marker)
            .unwrap();
        data[start..start + 4 + end].to_vec()
    };
    for part in ["[Content_Types].xml", VENDOR, "word/media/image.bin"] {
        assert_eq!(untouched_local(&bytes, part), untouched_local(&input, part));
    }
    let parsed = Zip::from_bytes(&bytes).unwrap();
    assert_eq!(
        parsed.bytes(VENDOR),
        Some(b"keep extension data".as_slice())
    );
}

#[test]
fn utf16_edits_keep_encoding_and_can_be_reverted_byte_exactly() {
    let raw = styles();
    let encode = |text: &str| {
        let mut bytes = vec![0xfe, 0xff];
        bytes.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
        bytes
    };
    let original = encode(&raw);
    let input = package(original.clone(), false);
    let mut writer = OoxmlWriter::from_bytes(&input).unwrap();
    writer
        .edit_xml_element(
            STYLES,
            |n| n.has_tag_name((W, "style")),
            |s| s.replace("标题一", "标题二"),
        )
        .unwrap();
    let expected = encode(&raw.replace("标题一", "标题二"));
    assert_eq!(writer.read_part(STYLES).unwrap().as_ref(), expected);
    writer.replace_part(STYLES, original).unwrap();
    assert_eq!(writer.to_bytes().unwrap(), input);
}

#[test]
fn signed_packages_allow_exact_export_but_reject_edits() {
    let input = package(styles().into_bytes(), true);
    let mut writer = OoxmlWriter::from_bytes(&input).unwrap();
    assert!(
        writer
            .edit_xml_element(
                STYLES,
                |n| n.has_tag_name((W, "sz")),
                |s| s.replace("28", "36")
            )
            .is_err()
    );
    assert_eq!(writer.to_bytes().unwrap(), input);
}
