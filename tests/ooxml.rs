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

const OPC_REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const OFFICE_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const STYLES_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml";
const NUMBERING_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml";

fn relationship_package(shared: bool) -> Vec<u8> {
    let original = package(styles().into_bytes(), false);
    let mut zip = Zip::from_bytes(&original).unwrap();
    // Namespaced prefixes and comments must survive metadata edits.
    let manifest = zip
        .entries
        .iter_mut()
        .find(|part| part.name == "[Content_Types].xml")
        .unwrap();
    let xml = String::from_utf8(manifest.bytes.clone())
        .unwrap()
        .replace("<Types xmlns=", "<ct:Types xmlns:ct=")
        .replace("</Types>", "<!--manifest--></ct:Types>")
        .replace("<Override ", "<ct:Override ");
    manifest.bytes = xml.into_bytes();
    let mut add = |name: &str, bytes: Vec<u8>| {
        zip.entries.push(ZipEntry {
            name: name.into(),
            bytes,
            directory: false,
        })
    };
    add("_rels/.rels", format!(r#"<Relationships xmlns="{OPC_REL}"><Relationship Id="main" Type="{OFFICE_REL}/officeDocument" Target="/{DOCUMENT}"/></Relationships>"#).into_bytes());
    if shared {
        add("word/_rels/document.xml.rels", format!(r#"<p:Relationships xmlns:p="{OPC_REL}"><p:Relationship Id="style" Type="{OFFICE_REL}/styles" Target="/word/styles.xml"/><!-- preserved --></p:Relationships>"#).into_bytes());
        add("word/header.xml", b"<header/>".to_vec());
        add("word/_RELS/header.xml.RELS", format!(r#"<Relationships xmlns="{OPC_REL}"><Relationship Id="shared" Type="{OFFICE_REL}/styles" Target="./styles.xml#anchor"/></Relationships>"#).into_bytes());
    } else {
        add("word/_rels/document.xml.rels", format!(r#"<p:Relationships xmlns:p="{OPC_REL}"><p:Relationship Id="external" Type="{OFFICE_REL}/hyperlink" Target="https://example.org/" TargetMode="External"/><!-- preserved --></p:Relationships>"#).into_bytes());
    }
    zip.to_bytes()
}

#[test]
fn related_part_edits_update_relationships_and_manifest_without_reserializing_other_xml() {
    use wpsio::RelationshipTarget;
    let bytes = relationship_package(false);
    let mut writer = OoxmlWriter::from_bytes(&bytes).unwrap();
    let numbering = "custom/lists%20中文.xml".replace("中文", "%E4%B8%AD%E6%96%87");
    let payload =
        format!(r#"<w:numbering xmlns:w="{W}"><w:abstractNum w:abstractNumId="7"/></w:numbering>"#);
    let relationship_type = format!("{OFFICE_REL}/numbering");
    writer
        .insert_related_part(
            DOCUMENT,
            &numbering,
            payload.as_bytes().to_vec(),
            NUMBERING_TYPE,
            "numbering",
            &relationship_type,
        )
        .unwrap();
    assert_eq!(
        writer.content_type(&numbering).unwrap().as_deref(),
        Some(NUMBERING_TYPE)
    );
    assert_eq!(
        writer.read_part(&numbering).unwrap().as_ref(),
        payload.as_bytes()
    );
    let relationships = writer.relationships(Some(DOCUMENT)).unwrap();
    assert_eq!(
        relationships[0].target,
        RelationshipTarget::External("https://example.org/".into())
    );
    assert_eq!(
        relationships[1].target,
        RelationshipTarget::Internal {
            part: numbering.clone(),
            fragment: None
        }
    );
    let export = writer.to_bytes().unwrap();
    let mut reopened = OoxmlWriter::from_bytes(&export).unwrap();
    assert_eq!(
        reopened.relationships(Some(DOCUMENT)).unwrap(),
        relationships
    );
    let rels = reopened.read_part("word/_rels/document.xml.rels").unwrap();
    assert!(
        std::str::from_utf8(&rels)
            .unwrap()
            .contains(r#"<!-- preserved --><p:Relationship Id="numbering""#)
    );
    assert!(
        std::str::from_utf8(&rels)
            .unwrap()
            .contains("Target=\"../custom/")
    );
    assert_eq!(
        reopened.read_part(VENDOR).unwrap().as_ref(),
        b"keep extension data"
    );
    reopened.remove_related_part(DOCUMENT, "numbering").unwrap();
    assert!(reopened.read_part(&numbering).is_err());
    let deleted = reopened.to_bytes().unwrap();
    assert!(
        !deleted
            .windows(numbering.len())
            .any(|w| w == numbering.as_bytes())
    );
    let final_doc = OoxmlWriter::from_bytes(&deleted).unwrap();
    assert_eq!(
        final_doc.relationships(Some(DOCUMENT)).unwrap(),
        &relationships[..1]
    );
    writer.remove_related_part(DOCUMENT, "numbering").unwrap();
    assert_eq!(writer.to_bytes().unwrap().as_ref(), bytes);
}

#[test]
fn new_relationship_parts_get_a_content_type_and_shared_removal_is_atomic() {
    let shared = relationship_package(true);
    let mut writer = OoxmlWriter::from_bytes(&shared).unwrap();
    assert!(writer.remove_related_part(DOCUMENT, "style").is_err());
    assert_eq!(writer.to_bytes().unwrap().as_ref(), shared);

    let input = package(styles().into_bytes(), false);
    let mut writer = OoxmlWriter::from_bytes(&input).unwrap();
    let rel_type = format!("{OFFICE_REL}/styles");
    writer
        .insert_related_part(
            DOCUMENT,
            "word/extra-styles.xml",
            styles().into_bytes(),
            STYLES_TYPE,
            "rId3",
            &rel_type,
        )
        .unwrap();
    assert_eq!(
        writer
            .content_type("word/_rels/document.xml.rels")
            .unwrap()
            .as_deref(),
        Some("application/vnd.openxmlformats-package.relationships+xml")
    );
    let before = writer.to_bytes().unwrap().into_owned();
    assert!(
        writer
            .insert_related_part(
                DOCUMENT,
                "word/another.xml",
                vec![1],
                STYLES_TYPE,
                "rId3",
                &rel_type
            )
            .is_err()
    );
    assert!(
        writer
            .insert_related_part(
                DOCUMENT,
                "word/EXTRA-styles.xml",
                vec![1],
                STYLES_TYPE,
                "rId4",
                &rel_type
            )
            .is_err()
    );
    assert!(
        writer
            .insert_related_part(
                DOCUMENT,
                "word/%2fother.xml",
                vec![1],
                STYLES_TYPE,
                "rId4",
                &rel_type
            )
            .is_err()
    );
    assert_eq!(writer.to_bytes().unwrap().as_ref(), before);
    let reopened = OoxmlWriter::from_bytes(&before).unwrap();
    assert!(
        reopened
            .part_names()
            .any(|name| name == "word/extra-styles.xml")
    );
}

#[test]
fn ooxml_named_styles_follow_strict_relationships_and_keep_raw_formatting() {
    const STRICT: &str = "http://purl.oclc.org/ooxml/wordprocessingml/main";
    let input = relationship_package(false);
    let mut writer = OoxmlWriter::from_bytes(&input).unwrap();
    assert!(writer.read_styles(DOCUMENT).unwrap().is_none());
    let raw = format!(
        r#"<w:styles xmlns:w="{STRICT}"><w:docDefaults><w:rPrDefault/></w:docDefaults><w:style w:type="paragraph" w:styleId="Normal"><w:rPr><w:sz w:val="22"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="heading"><w:name w:val="标题"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:link w:val="HeadingChar"/></w:style></w:styles>"#
    );
    writer
        .insert_related_part(
            DOCUMENT,
            "custom/styles.xml",
            raw.into_bytes(),
            STYLES_TYPE,
            "strictStyles",
            "http://purl.oclc.org/ooxml/officeDocument/relationships/styles",
        )
        .unwrap();
    let styles = writer.read_styles(DOCUMENT).unwrap().unwrap();
    assert_eq!(styles.part, "custom/styles.xml");
    assert!(
        styles
            .defaults_xml
            .as_deref()
            .is_some_and(|xml| xml.contains("rPrDefault"))
    );
    let chain = styles.inheritance_chain("heading").unwrap();
    assert_eq!(chain[0].id.as_deref(), Some("Normal"));
    assert!(chain[0].xml.contains(r#"w:val="22""#));
    assert_eq!(chain[1].name.as_deref(), Some("标题"));
    assert_eq!(chain[1].linked.as_deref(), Some("HeadingChar"));

    writer
        .edit_xml_element(
            "custom/styles.xml",
            |node| node.has_tag_name((STRICT, "basedOn")),
            |xml| xml.replace("Normal", "heading"),
        )
        .unwrap();
    assert!(
        writer
            .read_styles(DOCUMENT)
            .unwrap()
            .unwrap()
            .inheritance_chain("heading")
            .is_err()
    );
}
