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

fn story_package(body: &str) -> Vec<u8> {
    let mut archive = Zip::from_bytes(&relationship_package(false)).unwrap();
    let document = archive
        .entries
        .iter_mut()
        .find(|part| part.name == DOCUMENT)
        .unwrap();
    document.bytes =
        format!(r#"<w:document xmlns:w="{W}"><w:body>{body}</w:body></w:document>"#).into_bytes();
    archive.to_bytes()
}

#[test]
fn table_grid_resolves_nested_and_merged_cells_and_row_splices_are_atomic() {
    let input = story_package(
        r#"
        <w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="5pt"/><w:gridCol w:w="200"/><w:gridCol/></w:tblGrid>
          <w:tr><w:trPr><w:gridBefore w:val="1"/></w:trPr>
            <w:tc><w:tcPr><w:gridSpan w:val="2"/><w:vMerge w:val="restart"/></w:tcPr><w:p/>
              <w:tbl><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl><w:p/>
            </w:tc>
          </w:tr><!-- untouched -->
          <w:tr><w:trPr><w:gridBefore w:val="1"/></w:trPr>
            <w:tc><w:tcPr><w:gridSpan w:val="2"/><w:vMerge/></w:tcPr><w:p/></w:tc>
          </w:tr>
        </w:tbl>
        <w:tbl><w:tr><w:tc><w:tcPr><w:hMerge w:val="restart"/></w:tcPr><w:p/></w:tc><w:tc><w:tcPr><w:hMerge/></w:tcPr><w:p/></w:tc></w:tr></w:tbl>
    "#,
    );
    let mut writer = OoxmlWriter::from_bytes(&input).unwrap();
    let tables = writer.read_tables(DOCUMENT).unwrap();
    let origin = wpsio::TableCellAddress {
        table: 0,
        row: 0,
        cell: 0,
    };
    assert_eq!(tables[0].grid_widths, [Some(100), Some(200), None]);
    assert_eq!(tables[0].rows[0].cells[0].columns, 1..3);
    assert_eq!(tables[0].rows[0].cells[0].row_span, 2);
    assert_eq!(tables[0].rows[1].cells[0].merged_into, Some(origin));
    assert_eq!(tables[1].parent, Some(origin));
    assert_eq!(tables[2].rows[0].cells[0].column_span, 2);
    assert!(writer.splice_table_rows(DOCUMENT, 0, 0..1, "").is_err());
    assert!(
        writer
            .splice_table_rows(DOCUMENT, 0, 2..2, "<w:tbl/>")
            .is_err()
    );
    assert_eq!(writer.to_bytes().unwrap().as_ref(), input);
    writer
        .splice_table_rows(DOCUMENT, 0, 1..2, "<w:tr><w:tc><w:p/></w:tc></w:tr>")
        .unwrap();
    writer
        .splice_table_rows(DOCUMENT, 0, 2..2, "<w:tr><w:tc><w:p/></w:tc></w:tr>")
        .unwrap();
    let tables = writer.read_tables(DOCUMENT).unwrap();
    assert_eq!(tables[0].rows.len(), 3);
    assert_eq!(tables[0].rows[0].cells[0].row_span, 1);
    let output = writer.to_bytes().unwrap();
    let reopened = OoxmlWriter::from_bytes(&output).unwrap();
    let document = reopened.read_part(DOCUMENT).unwrap();
    assert!(
        std::str::from_utf8(&document)
            .unwrap()
            .contains("<!-- untouched -->")
    );
    assert_eq!(
        reopened.read_part(VENDOR).unwrap().as_ref(),
        b"keep extension data"
    );
}

#[test]
fn row_splice_rejects_removing_the_last_row_without_changing_the_package() {
    let input = story_package(
        r#"<w:p><w:r><w:t>Before</w:t></w:r></w:p>
        <w:tbl><w:tblPr><w:tblW w:type="dxa" w:w="600"/></w:tblPr><w:tblGrid><w:gridCol w:w="600"/></w:tblGrid>
        <w:tr><w:tc><w:p><w:r><w:t>甲</w:t></w:r></w:p></w:tc></w:tr>
        <w:tr><w:tc><w:p><w:r><w:t>乙</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
        <w:p><w:r><w:t>After</w:t></w:r></w:p>"#,
    );
    let mut writer = OoxmlWriter::from_bytes(&input).unwrap();
    // A comment-only fragment is valid XML but does not insert a row.
    for fragment in ["", "  <!-- no row -->  "] {
        assert!(writer.splice_table_rows(DOCUMENT, 0, 0..2, fragment).is_err());
        assert_eq!(writer.to_bytes().unwrap().as_ref(), input.as_slice());
    }

    writer.splice_table_rows(DOCUMENT, 0, 0..1, "").unwrap();
    let one_row = writer.to_bytes().unwrap().into_owned();
    let mut writer = OoxmlWriter::from_bytes(&one_row).unwrap();
    assert_eq!(writer.read_tables(DOCUMENT).unwrap()[0].rows.len(), 1);
    assert!(writer.splice_table_rows(DOCUMENT, 0, 0..1, "").is_err());
    assert_eq!(writer.to_bytes().unwrap().as_ref(), one_row.as_slice());
    // Empty-range insertion with no fragment remains a no-op.
    writer.splice_table_rows(DOCUMENT, 0, 0..0, "").unwrap();
    assert_eq!(writer.to_bytes().unwrap().as_ref(), one_row.as_slice());

    // Replacing the last row, rather than deleting it, is still supported.
    writer.splice_table_rows(
        DOCUMENT, 0, 0..1,
        r#"<w:tr><w:tc><w:p><w:r><w:t>新行</w:t></w:r></w:p></w:tc></w:tr>"#,
    ).unwrap();
    let output = writer.to_bytes().unwrap();
    let reopened = OoxmlWriter::from_bytes(&output).unwrap();
    assert_eq!(reopened.read_tables(DOCUMENT).unwrap()[0].rows.len(), 1);
    let document = reopened.read_part(DOCUMENT).unwrap();
    let xml = std::str::from_utf8(&document).unwrap();
    assert!(xml.contains("新行") && xml.contains("Before") && xml.contains("After"));
    assert!(!xml.contains("甲") && !xml.contains("乙"));
    assert!(xml.contains(r#"<w:tblW w:type="dxa" w:w="600"/>"#));
    assert_eq!(reopened.read_part(VENDOR).unwrap().as_ref(), b"keep extension data");
}

#[test]
fn omitted_style_type_is_paragraph_in_default_named_and_inherited_formatting() {
    let story = story_package(
        r#"
          <w:p><w:r><w:t>Default body</w:t></w:r></w:p>
          <w:p><w:pPr><w:pStyle w:val="Base"/></w:pPr><w:r><w:t>Named body</w:t></w:r></w:p>
          <w:p><w:pPr><w:pStyle w:val="Heading"/></w:pPr>
             <w:r><w:t>Inherited title</w:t></w:r>
             <w:r><w:rPr><w:rStyle w:val="OtherPara"/></w:rPr><w:t>Not a character style</w:t></w:r>
          </w:p>
        "#,
    );
    let styles = format!(r#"<w:styles xmlns:w="{W}">
        <w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val="18"/></w:rPr></w:rPrDefault></w:docDefaults>
        <w:style w:styleId="Normal" w:default="1">
            <w:pPr><w:spacing w:after="120"/></w:pPr><w:rPr><w:sz w:val="22"/></w:rPr>
        </w:style>
        <w:style w:styleId="Base">
            <w:basedOn w:val="Normal"/>
            <w:pPr><w:ind w:left="720"/></w:pPr><w:rPr><w:b/></w:rPr>
        </w:style>
        <w:style w:type="paragraph" w:styleId="Heading">
            <w:basedOn w:val="Base"/>
            <w:rPr><w:color w:val="204080"/></w:rPr>
        </w:style>
        <w:style w:styleId="OtherPara"><w:rPr><w:sz w:val="88"/></w:rPr></w:style>
    </w:styles>"#);
    let mut writer = OoxmlWriter::from_bytes(&story).unwrap();
    writer.insert_related_part(
        DOCUMENT, "custom/styles.xml", styles.as_bytes().to_vec(), STYLES_TYPE,
        "styles", &format!("{OFFICE_REL}/styles"),
    ).unwrap();
    let bytes = writer.to_bytes().unwrap().into_owned();
    let reopened = OoxmlWriter::from_bytes(&bytes).unwrap();
    let paragraphs = reopened.resolve_formatting(DOCUMENT, DOCUMENT).unwrap();
    assert_eq!(paragraphs.len(), 3);
    for paragraph in &paragraphs {
        assert_eq!(paragraph.properties.get("spacing").unwrap().attribute("after"), Some("120"));
        for run in &paragraph.runs {
            // A paragraph-style ID is still not a character style, even
            // when its type attribute is absent.
            assert_eq!(run.properties.get("sz").unwrap().attribute("val"), Some("22"));
        }
    }
    assert!(paragraphs[0].properties.get("ind").is_none());
    assert!(paragraphs[0].runs[0].properties.get("b").is_none());
    for paragraph in &paragraphs[1..] {
        assert_eq!(paragraph.properties.get("ind").unwrap().attribute("left"), Some("720"));
        assert_eq!(paragraph.runs[0].properties.get("b").unwrap().attribute("val"), Some("1"));
    }
    for run in &paragraphs[2].runs {
        assert_eq!(run.properties.get("color").unwrap().attribute("val"), Some("204080"));
    }
    // The public declared style metadata and untouched package bytes remain
    // byte-for-byte faithful. Resolve the default semantically, not on save.
    let sheet = reopened.read_styles(DOCUMENT).unwrap().unwrap();
    assert_eq!(sheet.style("Normal").unwrap().kind, None);
    assert_eq!(sheet.style("Base").unwrap().kind, None);
    assert_eq!(reopened.read_part("custom/styles.xml").unwrap().as_ref(), styles.as_bytes());
    assert_eq!(reopened.to_bytes().unwrap().as_ref(), bytes.as_slice());
}

#[test]
fn cascade_applies_table_conditions_numbering_named_styles_and_direct_properties() {
    let input = story_package(
        r#"
      <w:tbl><w:tblPr><w:tblStyle w:val="Grid"/><w:tblLook w:val="06A0"/></w:tblPr>
      <w:tr><w:tc><w:p><w:pPr><w:pStyle w:val="Derived"/><w:ind w:right="300"/></w:pPr>
      <w:r><w:t>One</w:t></w:r>
      <w:r><w:rPr><w:rStyle w:val="Em"/><w:i w:val="0"/><w:rFonts w:ascii="Literal"/></w:rPr><w:t>Two</w:t></w:r>
      </w:p></w:tc></w:tr></w:tbl>
      <w:p><w:r><w:t>Default</w:t></w:r></w:p>
    "#,
    );
    let mut writer = OoxmlWriter::from_bytes(&input).unwrap();
    let styles = format!(
        r#"<w:styles xmlns:w="{W}">
      <w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val="20"/><w:rFonts w:asciiTheme="minorHAnsi" w:eastAsia="CJK"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="90"/></w:pPr></w:pPrDefault></w:docDefaults>
      <w:style w:type="paragraph" w:styleId="Normal" w:default="1"><w:rPr><w:sz w:val="22"/></w:rPr></w:style>
      <w:style w:type="paragraph" w:styleId="Base"><w:pPr><w:spacing w:before="100"/><w:numPr><w:numId w:val="7"/></w:numPr></w:pPr><w:rPr><w:b/><w:i/></w:rPr></w:style>
      <w:style w:type="paragraph" w:styleId="Derived"><w:basedOn w:val="Base"/><w:pPr><w:ind w:firstLine="80"/></w:pPr><w:rPr><w:b/><w:i w:val="0"/></w:rPr></w:style>
      <w:style w:type="character" w:styleId="Em"><w:rPr><w:b/></w:rPr></w:style>
      <w:style w:type="table" w:styleId="Grid">
         <w:rPr><w:color w:val="111111"/></w:rPr>
         <w:tblStylePr w:type="firstRow"><w:rPr><w:color w:val="222222"/></w:rPr></w:tblStylePr>
         <w:tblStylePr w:type="nwCell"><w:rPr><w:color w:val="333333"/></w:rPr><w:tcPr><w:shd w:fill="008000"/></w:tcPr></w:tblStylePr>
      </w:style></w:styles>"#
    );
    let numbering = format!(
        r#"<w:numbering xmlns:w="{W}"><w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:pPr><w:ind w:left="640"/></w:pPr><w:rPr><w:rFonts w:ascii="Symbol"/></w:rPr></w:lvl></w:abstractNum><w:num w:numId="7"><w:abstractNumId w:val="1"/></w:num></w:numbering>"#
    );
    writer
        .insert_related_part(
            DOCUMENT,
            "custom/styles.xml",
            styles.into_bytes(),
            STYLES_TYPE,
            "styles",
            &format!("{OFFICE_REL}/styles"),
        )
        .unwrap();
    writer
        .insert_related_part(
            DOCUMENT,
            "custom/nums.xml",
            numbering.into_bytes(),
            NUMBERING_TYPE,
            "numbering",
            &format!("{OFFICE_REL}/numbering"),
        )
        .unwrap();
    let result = writer.resolve_formatting(DOCUMENT, DOCUMENT).unwrap();
    let in_table = &result[0];
    let ind = in_table.properties.get("ind").unwrap();
    assert_eq!(
        (
            ind.attribute("left"),
            ind.attribute("firstLine"),
            ind.attribute("right")
        ),
        (Some("640"), Some("80"), Some("300"))
    );
    let spacing = in_table.properties.get("spacing").unwrap();
    assert_eq!(
        (spacing.attribute("before"), spacing.attribute("after")),
        (Some("100"), Some("90"))
    );
    assert_eq!(
        in_table
            .numbering_mark
            .get("rFonts")
            .unwrap()
            .attribute("ascii"),
        Some("Symbol")
    );
    let fill = in_table
        .cell_properties
        .as_ref()
        .and_then(|p| p.get("shd"))
        .and_then(|p| p.attribute("fill"));
    assert_eq!(fill, Some("008000"));
    let first = &in_table.runs[0].properties;
    assert_eq!(first.get("color").unwrap().attribute("val"), Some("333333"));
    assert_eq!(first.get("b").unwrap().attribute("val"), Some("0"));
    assert_eq!(first.get("i").unwrap().attribute("val"), Some("1"));
    assert_eq!(first.get("sz").unwrap().attribute("val"), Some("20"));
    let second = &in_table.runs[1].properties;
    assert_eq!(second.get("b").unwrap().attribute("val"), Some("1"));
    assert_eq!(second.get("i").unwrap().attribute("val"), Some("0"));
    let fonts = second.get("rFonts").unwrap();
    assert_eq!(
        (
            fonts.attribute("ascii"),
            fonts.attribute("asciiTheme"),
            fonts.attribute("eastAsia")
        ),
        (Some("Literal"), None, Some("CJK"))
    );
    assert_eq!(
        result[1].runs[0]
            .properties
            .get("sz")
            .unwrap()
            .attribute("val"),
        Some("22")
    );
}

#[test]
fn rectangular_merge_preserves_text_order_and_outside_cells() {
    let input = story_package(
        r#"
        <w:tbl><w:tblGrid><w:gridCol w:w="200"/><w:gridCol w:w="300"/><w:gridCol w:w="500"/></w:tblGrid>
        <w:tr><w:tc><w:tcPr><w:tcW w:w="200" w:type="dxa"/><w:shd w:fill="AABBCC"/></w:tcPr><w:p><w:r><w:t>A</w:t></w:r></w:p></w:tc><w:tc><!-- keep inside --><w:tcPr/><w:p><w:r><w:t>B</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Outside</w:t></w:r></w:p></w:tc></w:tr>
        <w:tr><w:tc><w:tcPr/><w:p><w:r><w:t>C</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>D</w:t></w:r></w:p></w:tc><w:tc><w:p/></w:tc></w:tr>
        </w:tbl>
    "#,
    );
    let mut writer = OoxmlWriter::from_bytes(&input).unwrap();
    let original = writer.read_part(DOCUMENT).unwrap().into_owned();
    let outside = writer.read_tables(DOCUMENT).unwrap()[0].rows[0].cells[2]
        .xml_range
        .clone();
    writer.merge_table_cells(DOCUMENT, 0, 0..2, 0..2).unwrap();
    let output = writer.to_bytes().unwrap();
    let reopened = OoxmlWriter::from_bytes(&output).unwrap();
    let tables = reopened.read_tables(DOCUMENT).unwrap();
    let anchor = &tables[0].rows[0].cells[0];
    assert_eq!((anchor.column_span, anchor.row_span), (2, 2));
    assert_eq!(
        tables[0].rows[1].cells[0].merged_into,
        Some(wpsio::TableCellAddress {
            table: 0,
            row: 0,
            cell: 0
        })
    );
    let document = reopened.read_part(DOCUMENT).unwrap();
    let xml = std::str::from_utf8(&document).unwrap();
    let selected = &xml[anchor.xml_range.clone()];
    let parsed = roxmltree::Document::parse(xml).unwrap();
    let letters: Vec<_> = parsed
        .descendants()
        .filter(|n| n.has_tag_name((W, "t")) && anchor.xml_range.contains(&n.range().start))
        .filter_map(|n| n.text())
        .collect();
    assert_eq!(letters, ["A", "B", "C", "D"]);
    assert!(selected.contains("<!-- keep inside -->"));
    assert!(selected.contains(r#"w:w="500""#) && selected.contains("AABBCC"));
    assert_eq!(
        &document[tables[0].rows[0].cells[1].xml_range.clone()],
        &original[outside]
    );
    assert!(writer.merge_table_cells(DOCUMENT, 0, 0..2, 1..3).is_err());
    assert_eq!(writer.to_bytes().unwrap(), output);
}

#[test]
fn rectangular_merge_preserves_cell_width_when_grid_width_is_unknown() {
    // The grid can omit a column width. A stored preferred cell width
    // is independent evidence; losing tcW would silently mean auto.
    for (grid, anchor_width, expected_width) in [
        (r#"<w:gridCol w:w="400"/><w:gridCol/>"#,
         r#"<w:tcW w:type="pct" w:w="2500"/>"#,
         Some(r#"<w:tcW w:type="pct" w:w="2500"/>"#)),
        (r#"<w:gridCol/><w:gridCol w:w="600"/>"#,
         r#"<w:tcW w:type="dxa" w:w="400"/>"#,
         Some(r#"<w:tcW w:type="dxa" w:w="400"/>"#)),
        (r#"<w:gridCol w:w="400"/><w:gridCol w:w="600"/>"#,
         r#"<w:tcW w:type="pct" w:w="2500"/>"#,
         Some(r#"<w:tcW w:w="1000" w:type="dxa"/>"#)),
        (r#"<w:gridCol w:w="400"/><w:gridCol/>"#,
         "",
         None),
    ] {
        let input = story_package(&format!(
            r#"<w:tbl><w:tblGrid>{grid}<w:gridCol w:w="200"/></w:tblGrid>
            <w:tr><w:tc><w:tcPr>{anchor_width}<w:shd w:fill="AABBCC"/></w:tcPr><w:p><w:r><w:t>甲</w:t></w:r></w:p></w:tc>
            <w:tc><w:tcPr><w:tcW w:type="dxa" w:w="600"/></w:tcPr><w:p><w:r><w:t>乙</w:t></w:r></w:p></w:tc>
            <w:tc><w:tcPr><w:tcW w:type="dxa" w:w="200"/></w:tcPr><w:p><w:r><w:t>Outside</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#
        ));
        let mut writer = OoxmlWriter::from_bytes(&input).unwrap();
        let original = writer.read_part(DOCUMENT).unwrap().into_owned();
        let before = writer.read_tables(DOCUMENT).unwrap();
        let outside = before[0].rows[0].cells[2].xml_range.clone();
        writer.merge_table_cells(DOCUMENT, 0, 0..1, 0..2).unwrap();
        let bytes = writer.to_bytes().unwrap();
        let reopened = OoxmlWriter::from_bytes(&bytes).unwrap();
        let tables = reopened.read_tables(DOCUMENT).unwrap();
        let cells = &tables[0].rows[0].cells;
        assert_eq!(cells.len(), 2);
        assert_eq!(cells[0].column_span, 2);
        let xml = reopened.read_part(DOCUMENT).unwrap();
        let merged = std::str::from_utf8(&xml[cells[0].xml_range.clone()]).unwrap();
        match expected_width {
            Some(expected) => assert!(merged.contains(expected), "{merged}"),
            None => assert!(!merged.contains("<w:tcW"), "{merged}"),
        }
        assert!(merged.contains("AABBCC"));
        let wrapped = format!(r#"<root xmlns:w="{W}">{merged}</root>"#);
        let parsed = roxmltree::Document::parse(&wrapped).unwrap();
        let values: Vec<_> = parsed
            .descendants()
            .filter(|n| n.has_tag_name((W, "t")))
            .filter_map(|n| n.text())
            .collect();
        assert_eq!(values, ["甲", "乙"]);
        assert_eq!(&xml[cells[1].xml_range.clone()], &original[outside]);
        assert_eq!(reopened.read_part(VENDOR).unwrap().as_ref(), b"keep extension data");
    }
}

#[test]
fn column_edits_shrink_spans_and_preserve_vertical_merges_and_unaffected_cells() {
    let bytes = story_package(
        r#"
      <w:tbl><w:tblPr><w:tblW w:type="dxa" w:w="600"/></w:tblPr>
        <w:tblGrid><w:gridCol w:w="100"/><w:gridCol w:w="200"/><w:gridCol w:w="300"/></w:tblGrid>
        <w:tr><w:tc><w:tcPr><w:tcW w:type="dxa" w:w="300"/><w:gridSpan w:val="2"/><w:vMerge w:val="restart"/></w:tcPr><w:p><w:r><w:t>Keep origin</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Outside</w:t></w:r></w:p></w:tc></w:tr>
        <w:tr><w:tc><w:tcPr><w:gridSpan w:val="2"/><w:vMerge/></w:tcPr><w:p/></w:tc><w:tc><w:p/></w:tc></w:tr>
      </w:tbl>
    "#,
    );
    let mut writer = OoxmlWriter::from_bytes(&bytes).unwrap();
    let original = writer.read_part(DOCUMENT).unwrap().into_owned();
    let unchanged = writer.read_tables(DOCUMENT).unwrap()[0].rows[0].cells[1]
        .xml_range
        .clone();

    writer
        .insert_table_columns(DOCUMENT, 0, 1, &[50, 60])
        .unwrap();
    let table = writer.read_tables(DOCUMENT).unwrap().remove(0);
    assert_eq!(
        table.grid_widths,
        [Some(100), Some(50), Some(60), Some(200), Some(300)]
    );
    assert_eq!(table.rows[0].cells[0].columns, 0..4);
    assert_eq!(table.rows[0].cells[0].row_span, 2);
    writer.delete_table_columns(DOCUMENT, 0, 0..3).unwrap();
    let output = writer.to_bytes().unwrap();
    let reopened = OoxmlWriter::from_bytes(&output).unwrap();
    let table = reopened.read_tables(DOCUMENT).unwrap().remove(0);
    assert_eq!(table.grid_widths, [Some(200), Some(300)]);
    assert_eq!(table.rows[0].cells[0].columns, 0..1);
    assert_eq!(table.rows[0].cells[0].row_span, 2);
    assert_eq!(
        table.rows[1].cells[0].merged_into,
        Some(wpsio::TableCellAddress {
            table: 0,
            row: 0,
            cell: 0
        })
    );
    let document = reopened.read_part(DOCUMENT).unwrap();
    let xml = std::str::from_utf8(&document).unwrap();
    assert!(xml.contains(r#"w:type="dxa" w:w="500""#));
    assert!(xml.contains("Keep origin"));
    assert_eq!(
        &document[table.rows[0].cells[1].xml_range.clone()],
        &original[unchanged]
    );
    assert_eq!(
        reopened.read_part(VENDOR).unwrap().as_ref(),
        b"keep extension data"
    );
}

#[test]
fn column_edits_honor_implicit_dxa_preferred_widths_without_changing_other_units() {
    let bytes = story_package(
        r#"
        <w:tbl xmlns:v="urn:width-fixture">
          <w:tblPr><w:tblW w:w="1000" v:keep="table"/></w:tblPr>
          <w:tblGrid><w:gridCol w:w="100"/><w:gridCol w:w="200"/><w:gridCol w:w="300"/><w:gridCol w:w="400"/></w:tblGrid>
          <w:tr>
            <w:tc><w:tcPr><w:tcW w:w="300" v:keep="cell"/><w:gridSpan w:val="2"/></w:tcPr><w:p><w:r><w:t>Keep origin</w:t></w:r></w:p></w:tc>
            <w:tc><w:p/></w:tc><w:tc><w:p/></w:tc>
          </w:tr>
          <w:tr><w:trPr><w:gridBefore w:val="2"/><w:gridAfter w:val="1"/><w:wBefore w:w="300" v:keep="before"/><w:wAfter w:w="400" v:keep="after"/></w:trPr>
            <w:tc><w:p><w:r><w:t>Kept in row</w:t></w:r></w:p></w:tc>
          </w:tr>
          <w:tr>
            <w:tc><w:tcPr><w:tcW w:type="pct" w:w="2500"/><w:gridSpan w:val="2"/></w:tcPr><w:p/></w:tc>
            <w:tc><w:tcPr><w:tcW w:type="auto" w:w="0"/><w:gridSpan w:val="2"/></w:tcPr><w:p/></w:tc>
          </w:tr>
          <w:tr>
            <w:tc><w:tcPr><w:tcW w:w="invalid" v:keep="invalid"/><w:gridSpan w:val="2"/></w:tcPr><w:p/></w:tc>
            <w:tc><w:tcPr><w:gridSpan w:val="2"/></w:tcPr><w:p/></w:tc>
          </w:tr>
        </w:tbl>
        "#,
    );
    let mut writer = OoxmlWriter::from_bytes(&bytes).unwrap();
    writer.insert_table_columns(DOCUMENT, 0, 1, &[50]).unwrap();
    writer.insert_table_columns(DOCUMENT, 0, 5, &[60]).unwrap();
    // wBefore and wAfter both changed, along with the spanning cell and
    // table preference. The original implicit type and extension attrs stay.
    let changed = writer.read_part(DOCUMENT).unwrap();
    let xml = std::str::from_utf8(&changed).unwrap();
    for fragment in [
        r#"<w:tblW w:w="1110" v:keep="table"/>"#,
        r#"<w:tcW w:w="350" v:keep="cell"/>"#,
        r#"<w:wBefore w:w="350" v:keep="before"/>"#,
        r#"<w:wAfter w:w="460" v:keep="after"/>"#,
    ] {
        assert!(xml.contains(fragment), "missing {fragment}");
    }
    drop(changed);
    writer.delete_table_columns(DOCUMENT, 0, 0..1).unwrap();
    // Delete the last inserted column too; the first old grid width was 100.
    writer.delete_table_columns(DOCUMENT, 0, 4..5).unwrap();
    let output = writer.to_bytes().unwrap();
    let reopened = OoxmlWriter::from_bytes(&output).unwrap();
    let document = reopened.read_part(DOCUMENT).unwrap();
    let xml = std::str::from_utf8(&document).unwrap();
    for fragment in [
        r#"<w:tblW w:w="950" v:keep="table"/>"#,
        r#"<w:tcW w:w="250" v:keep="cell"/>"#,
        r#"<w:wBefore w:w="250" v:keep="before"/>"#,
        r#"<w:wAfter w:w="400" v:keep="after"/>"#,
        r#"<w:tcW w:type="pct" w:w="2500"/>"#,
        r#"<w:tcW w:type="auto" w:w="0"/>"#,
        r#"<w:tcW w:w="invalid" v:keep="invalid"/>"#,
        "Keep origin", "Kept in row",
    ] {
        assert!(xml.contains(fragment), "missing {fragment}");
    }
    let table = reopened.read_tables(DOCUMENT).unwrap().remove(0);
    assert_eq!(table.grid_widths, [Some(50), Some(200), Some(300), Some(400)]);
    assert_eq!(table.rows[0].cells[0].columns, 0..2);
    assert_eq!((table.rows[1].grid_before, table.rows[1].grid_after),(2,1));
    assert_eq!(reopened.read_part(VENDOR).unwrap().as_ref(), b"keep extension data");

    let mut splitter = OoxmlWriter::from_bytes(&output).unwrap();
    splitter.split_table_cell(DOCUMENT, wpsio::TableCellAddress { table: 0, row: 0, cell: 0 }).unwrap();
    let split_bytes = splitter.to_bytes().unwrap();
    let split = OoxmlWriter::from_bytes(&split_bytes).unwrap();
    let document = split.read_part(DOCUMENT).unwrap();
    let xml = std::str::from_utf8(&document).unwrap();
    assert!(xml.contains(r#"<w:tcW w:w="50" v:keep="cell"/>"#));
    assert_eq!(split.read_tables(DOCUMENT).unwrap()[0].rows[0].cells[0].columns, 0..1);
    assert!(xml.contains("Keep origin"));
}

#[test]
fn implicit_dxa_cell_widths_supply_missing_grid_without_inventing_other_units() {
    let bytes = story_package(
        r#"
        <w:tbl><w:tblPr><w:tblW w:w="300"/></w:tblPr><w:tr>
        <w:tc><w:tcPr><w:tcW w:w="100"/></w:tcPr><w:p><w:r><w:t>First</w:t></w:r></w:p></w:tc>
        <w:tc><w:tcPr><w:tcW w:w="200"/></w:tcPr><w:p><w:r><w:t>Second</w:t></w:r></w:p></w:tc>
        </w:tr></w:tbl>
        <w:tbl><w:tr>
        <w:tc><w:tcPr><w:tcW w:w="30%"/></w:tcPr><w:p/></w:tc>
        <w:tc><w:tcPr><w:tcW w:w="garbage"/></w:tcPr><w:p/></w:tc>
        </w:tr></w:tbl>
        "#,
    );
    let mut writer = OoxmlWriter::from_bytes(&bytes).unwrap();
    writer.insert_table_columns(DOCUMENT, 0, 1, &[50]).unwrap();
    writer.insert_table_columns(DOCUMENT, 1, 1, &[50]).unwrap();
    let output = writer.to_bytes().unwrap();
    let reopened = OoxmlWriter::from_bytes(&output).unwrap();
    let tables = reopened.read_tables(DOCUMENT).unwrap();
    assert_eq!(tables[0].grid_widths, [Some(100), Some(50), Some(200)]);
    assert_eq!(tables[1].grid_widths, [None, Some(50), None]);
    let document = reopened.read_part(DOCUMENT).unwrap();
    let xml = std::str::from_utf8(&document).unwrap();
    for fragment in [r#"<w:tblW w:w="350"/>"#, r#"<w:tcW w:w="100"/>"#, r#"<w:tcW w:w="200"/>"#, r#"<w:tcW w:w="30%"/>"#, r#"<w:tcW w:w="garbage"/>"#, "First", "Second"] {
        assert!(xml.contains(fragment), "missing {fragment}");
    }
}

#[test]
fn literal_width_units_override_conflicting_types_and_split_keeps_extension_attrs() {
    // Each origin spans the first two grid columns (100 + 200). The
    // inserted 50-twip column extends that span. All other cells remain.
    let cases = [
        ("physical", r#"w:type="pct" w:w="15pt""#, r#"w:type="dxa" w:w="350""#, r#"w:type="dxa" w:w="100""#),
        ("percent-implicit", r#"w:w="30%""#, r#"w:w="30%""#, r#"w:w="100""#),
        ("percent-conflicting", r#"w:type="dxa" w:w="30%""#, r#"w:type="dxa" w:w="30%""#, r#"w:type="dxa" w:w="100""#),
        ("legacy-percent", r#"w:type="pct" w:w="2500""#, r#"w:type="pct" w:w="2500""#, r#"w:type="dxa" w:w="100""#),
        ("auto", r#"w:type="auto" w:w="0""#, r#"w:type="auto" w:w="0""#, r#"w:type="dxa" w:w="100""#),
        ("nil", r#"w:type="nil" w:w="0""#, r#"w:type="nil" w:w="0""#, r#"w:type="dxa" w:w="100""#),
        ("bad", r#"w:type="pct" w:w="bad""#, r#"w:type="pct" w:w="bad""#, r#"w:type="pct" w:w="bad""#),
        ("unknown-type", r#"w:type="future" w:w="300""#, r#"w:type="future" w:w="300""#, r#"w:type="future" w:w="300""#),
        ("overflow", r#"w:w="4294967296""#, r#"w:w="4294967296""#, r#"w:w="4294967296""#),
        ("bad-unit", r#"w:w="1e2pt""#, r#"w:w="1e2pt""#, r#"w:w="1e2pt""#),
        ("unit-overflow", r#"w:w="999999999in""#, r#"w:w="999999999in""#, r#"w:w="999999999in""#),
        ("negative", r#"w:w="-15pt""#, r#"w:w="-15pt""#, r#"w:w="-15pt""#),
        ("bad-percent", r#"w:w="30..2%""#, r#"w:w="30..2%""#, r#"w:w="30..2%""#),
        ("no-value", r#"w:type="dxa""#, r#"w:w="350" w:type="dxa""#, r#"w:w="100" w:type="dxa""#),
    ];
    let mut body=String::from(r#"<w:tbl xmlns:v="urn:width-fixture">
        <w:tblPr><w:tblW w:type="pct" w:w="50pt" v:keep="table"/></w:tblPr>
        <w:tblGrid><w:gridCol w:w="100"/><w:gridCol w:w="200"/><w:gridCol w:w="300"/><w:gridCol w:w="400"/></w:tblGrid>"#);
    for (id,original,_,_) in cases {
        body.push_str(&format!(r#"<w:tr>
            <w:tc><w:tcPr><w:tcW {original} v:keep="{id}"/><w:gridSpan w:val="2"/></w:tcPr><w:p><w:r><w:t>{id}</w:t></w:r></w:p></w:tc>
            <w:tc><w:tcPr><w:gridSpan w:val="2"/></w:tcPr><w:p/></w:tc></w:tr>"#));
    }
    body.push_str(r#"<w:tr><w:trPr><w:gridBefore w:val="2"/><w:gridAfter w:val="1"/>
        <w:wBefore w:type="pct" w:w="15pt" v:keep="before"/><w:wAfter w:type="dxa" w:w="40%" v:keep="after"/></w:trPr>
        <w:tc><w:p/></w:tc></w:tr></w:tbl>"#);
    let bytes=story_package(&body);
    let mut writer=OoxmlWriter::from_bytes(&bytes).unwrap();
    writer.insert_table_columns(DOCUMENT,0,1,&[50]).unwrap();
    writer.insert_table_columns(DOCUMENT,0,5,&[60]).unwrap();
    let resized=writer.to_bytes().unwrap();
    let reopened=OoxmlWriter::from_bytes(&resized).unwrap();
    let document=reopened.read_part(DOCUMENT).unwrap();
    let xml=std::str::from_utf8(&document).unwrap();
    assert!(xml.contains(r#"<w:tblW w:type="dxa" w:w="1110" v:keep="table"/>"#));
    assert!(xml.contains(r#"<w:wBefore w:type="dxa" w:w="350" v:keep="before"/>"#));
    assert!(xml.contains(r#"<w:wAfter w:type="dxa" w:w="40%" v:keep="after"/>"#));
    for (id,_,resize,_) in cases {
        let expected=format!(r#"<w:tcW {resize} v:keep="{id}"/>"#);
        assert!(xml.contains(&expected),"resize missing {expected}");
    }
    let table=reopened.read_tables(DOCUMENT).unwrap().remove(0);
    assert_eq!(table.grid_widths,[Some(100),Some(50),Some(200),Some(300),Some(400),Some(60)]);
    assert_eq!((table.rows[cases.len()].grid_before,table.rows[cases.len()].grid_after),(3,2));
    let mut split=OoxmlWriter::from_bytes(&resized).unwrap();
    for row in 0..cases.len() {
        split.split_table_cell(DOCUMENT,wpsio::TableCellAddress{table:0,row,cell:0}).unwrap();
    }
    let split_bytes=split.to_bytes().unwrap();
    let reopened=OoxmlWriter::from_bytes(&split_bytes).unwrap();
    let table=reopened.read_tables(DOCUMENT).unwrap().remove(0);
    let document=reopened.read_part(DOCUMENT).unwrap();
    let xml=std::str::from_utf8(&document).unwrap();
    for (row,(id,_,_,split)) in cases.into_iter().enumerate() {
        let expected=format!(r#"<w:tcW {split} v:keep="{id}"/>"#);
        let cell=&table.rows[row].cells[0];
        let origin=&xml[cell.xml_range.clone()];
        assert!(origin.contains(&expected),"split missing {expected}");
        assert!(origin.contains(&format!("<w:t>{id}</w:t>")));
        assert_eq!(cell.columns,0..1);
    }
    assert_eq!(reopened.read_part(VENDOR).unwrap().as_ref(),b"keep extension data");
}

#[test]
fn contradictory_literal_unit_can_infer_grid_but_percentage_cannot_and_overflow_is_atomic() {
    let bytes=story_package(r#"
        <w:tbl><w:tr>
            <w:tc><w:tcPr><w:tcW w:type="pct" w:w="5pt"/></w:tcPr><w:p/></w:tc>
            <w:tc><w:tcPr><w:tcW w:type="dxa" w:w="25%"/></w:tcPr><w:p/></w:tc>
        </w:tr></w:tbl>
        <w:tbl><w:tblPr><w:tblW w:w="4294967295"/></w:tblPr>
            <w:tblGrid><w:gridCol w:w="4294967294"/><w:gridCol w:w="1"/></w:tblGrid>
            <w:tr><w:tc><w:tcPr><w:tcW w:w="4294967295"/><w:gridSpan w:val="2"/></w:tcPr><w:p/></w:tc></w:tr>
        </w:tbl>"#);
    let mut writer=OoxmlWriter::from_bytes(&bytes).unwrap();
    assert!(writer.insert_table_columns(DOCUMENT,1,1,&[1]).is_err());
    assert_eq!(writer.to_bytes().unwrap().as_ref(),bytes);
    writer.insert_table_columns(DOCUMENT,0,1,&[50]).unwrap();
    let output=writer.to_bytes().unwrap();
    let reopened=OoxmlWriter::from_bytes(&output).unwrap();
    let tables=reopened.read_tables(DOCUMENT).unwrap();
    assert_eq!(tables[0].grid_widths,[Some(100),Some(50),None]);
    assert_eq!(tables[1].grid_widths,[Some(4294967294),Some(1)]);
    let document=reopened.read_part(DOCUMENT).unwrap();
    let xml=std::str::from_utf8(&document).unwrap();
    assert!(xml.contains(r#"<w:tcW w:type="pct" w:w="5pt"/>"#));
    assert!(xml.contains(r#"<w:tcW w:type="dxa" w:w="25%"/>"#));
}
#[test]
fn strict_preferred_width_edits_use_exact_unit_literals_with_aliases_and_defaults() {
    const STRICT: &str = "http://purl.oclc.org/ooxml/wordprocessingml/main";
    const STRICT_REL: &str = "http://purl.oclc.org/ooxml/officeDocument/relationships";
    let mut zip=Zip::from_bytes(&relationship_package(false)).unwrap();
    // Build an actual Strict story in the package, including the office
    // relationship kind, and use alternate prefixes for width attributes.
    for part in &mut zip.entries {
        if part.name.ends_with(".rels") {
            part.bytes=String::from_utf8(part.bytes.clone()).unwrap().replace(OFFICE_REL,STRICT_REL).into_bytes();
        }
        if part.name==DOCUMENT {
            part.bytes=format!(r#"<s:document xmlns:s="{STRICT}" xmlns:q="{STRICT}" xmlns:v="urn:strict-width-fixture">
                <s:body><s:tbl>
                    <s:tblPr><s:tblW q:type="pct" q:w="15pt" v:keep="table"/></s:tblPr>
                    <s:tblGrid><s:gridCol s:w="100"/><s:gridCol s:w="200"/></s:tblGrid>
                    <s:tr><s:tc><s:tcPr><s:tcW q:type="pct" q:w="30%" v:keep="percent"/>
                        <s:gridSpan s:val="2"/></s:tcPr><s:p><s:r><s:t>Strict percent</s:t></s:r></s:p></s:tc></s:tr>
                    <s:tr><s:tc><s:tcPr><s:tcW q:type="dxa" v:keep="default"/>
                        <s:gridSpan s:val="2"/></s:tcPr><s:p><s:r><s:t>Strict default</s:t></s:r></s:p></s:tc></s:tr>
                </s:tbl></s:body></s:document>"#).into_bytes();
        }
    }
    let bytes=zip.to_bytes();
    let mut writer=OoxmlWriter::from_bytes(&bytes).unwrap();
    // 300 + 50 = 350 twips = 17.5pt; +1 = 351 twips = 17.55pt.
    // The Strict XSD CT_TblWidth.w uses ST_MeasurementOrPercent, whose
    // universal-measure lexical branch accepts these unit literals, not
    // bare 350. The original pct+physical width is valid and had been
    // skipped by the old type-only filter; rev2 made it schema-invalid.
    for (boundary,inserted,expected_grid,expected_value) in [
        (1,50,vec![Some(100),Some(50),Some(200)],"17.5pt"),
        (2,1,vec![Some(100),Some(50),Some(1),Some(200)],"17.55pt"),
        (3,9,vec![Some(100),Some(50),Some(1),Some(9),Some(200)],"18pt"),
    ] {
        writer.insert_table_columns(DOCUMENT,0,boundary,&[inserted]).unwrap();
        let output=writer.to_bytes().unwrap();
        let reopened=OoxmlWriter::from_bytes(&output).unwrap();
        let tables=reopened.read_tables(DOCUMENT).unwrap();
        assert_eq!(tables[0].grid_widths,expected_grid);
        let document=reopened.read_part(DOCUMENT).unwrap();
        let xml=std::str::from_utf8(&document).unwrap();
        let parsed=roxmltree::Document::parse(xml).unwrap();
        let width=|id:&str| parsed.descendants().find(|n|
            n.attribute(("urn:strict-width-fixture","keep"))==Some(id)).unwrap();
        for id in ["table","default"] {
            let node=width(id);
            assert_eq!(node.attribute((STRICT,"w")),Some(expected_value));
            assert_eq!(node.attribute((STRICT,"type")),Some("dxa"));
            // Lexical alternative of the Strict XSD; no bare integer.
            let pt=node.attribute((STRICT,"w")).unwrap().strip_suffix("pt").unwrap();
            assert!(pt.split('.').all(|p|!p.is_empty()&&p.bytes().all(|b|b.is_ascii_digit())));
        }
        let percent=width("percent");
        assert_eq!(percent.attribute((STRICT,"type")),Some("pct"));
        assert_eq!(percent.attribute((STRICT,"w")),Some("30%"));
        assert!(xml.contains("Strict percent")&&xml.contains("Strict default"));
        assert_eq!(reopened.read_part(VENDOR).unwrap().as_ref(),b"keep extension data");
    }
    // Delete the three inserted columns; preserve exact original table
    // grid and record the decimal conversion in the reopened document.
    writer.delete_table_columns(DOCUMENT,0,1..4).unwrap();
    let result=writer.to_bytes().unwrap();
    let reopened=OoxmlWriter::from_bytes(&result).unwrap();
    let document=reopened.read_part(DOCUMENT).unwrap();
    let parsed=roxmltree::Document::parse(std::str::from_utf8(&document).unwrap()).unwrap();
    assert_eq!(parsed.descendants().find(|n|n.has_tag_name((STRICT,"tblW"))).unwrap().attribute((STRICT,"w")),Some("15pt"));
    assert_eq!(reopened.read_tables(DOCUMENT).unwrap()[0].grid_widths,[Some(100),Some(200)]);
}
#[test]
fn column_edits_adjust_omitted_columns_and_fail_atomically_when_a_row_would_empty() {
    let bytes = story_package(
        r#"
        <w:tbl>
          <w:tblGrid><w:gridCol w:w="100"/><w:gridCol w:w="200"/><w:gridCol w:w="300"/></w:tblGrid>
          <w:tr><w:trPr><w:gridBefore w:val="1"/><w:gridAfter w:val="1"/><w:wBefore w:type="dxa" w:w="100"/></w:trPr><w:tc><w:p><w:r><w:t>Kept</w:t></w:r></w:p></w:tc></w:tr>
          <w:tr><w:tc><w:p><w:r><w:t>Removed</w:t></w:r></w:p></w:tc><w:tc><w:p/></w:tc><w:tc><w:p/></w:tc></w:tr>
        </w:tbl>
    "#,
    );
    let mut writer = OoxmlWriter::from_bytes(&bytes).unwrap();
    assert!(writer.delete_table_columns(DOCUMENT, 0, 1..2).is_err());
    assert_eq!(writer.to_bytes().unwrap().as_ref(), bytes);
    writer.insert_table_columns(DOCUMENT, 0, 0, &[20]).unwrap();
    let table = writer.read_tables(DOCUMENT).unwrap().remove(0);
    assert_eq!(table.rows[0].grid_before, 2);
    assert_eq!(table.rows[1].cells.len(), 4);
    writer.delete_table_columns(DOCUMENT, 0, 0..2).unwrap();
    let table = writer.read_tables(DOCUMENT).unwrap().remove(0);
    assert_eq!(
        (table.rows[0].grid_before, table.rows[0].grid_after),
        (0, 1)
    );
    let xml = writer.read_part(DOCUMENT).unwrap();
    let text = std::str::from_utf8(&xml).unwrap();
    assert!(text.contains("Kept") && !text.contains("Removed") && !text.contains("w:wBefore"));
}

#[test]
fn splitting_a_rectangular_merge_retains_content_in_the_origin() {
    let bytes = story_package(
        r#"
        <w:tbl>
          <w:tblGrid><w:gridCol w:w="100"/><w:gridCol w:w="200"/></w:tblGrid>
          <w:tr><w:tc><w:tcPr><w:tcW w:type="dxa" w:w="300"/><w:gridSpan w:val="2"/><w:vMerge w:val="restart"/><w:shd w:fill="AABBCC"/></w:tcPr><w:p><w:r><w:t>Retained</w:t></w:r></w:p></w:tc></w:tr>
          <w:tr><w:tc><w:tcPr><w:gridSpan w:val="2"/><w:vMerge/></w:tcPr><w:p/></w:tc></w:tr>
        </w:tbl>
    "#,
    );
    let mut writer = OoxmlWriter::from_bytes(&bytes).unwrap();
    writer
        .split_table_cell(
            DOCUMENT,
            wpsio::TableCellAddress {
                table: 0,
                row: 1,
                cell: 0,
            },
        )
        .unwrap();
    let table = writer.read_tables(DOCUMENT).unwrap().remove(0);
    assert!(table.rows.iter().all(|r| {
        r.cells.len() == 2
            && r.cells
                .iter()
                .all(|c| c.row_span == 1 && c.column_span == 1 && c.merged_into.is_none())
    }));
    let xml = writer.read_part(DOCUMENT).unwrap();
    let text = std::str::from_utf8(&xml).unwrap();
    let first = &text[table.rows[0].cells[0].xml_range.clone()];
    assert!(
        first.contains("Retained") && first.contains("AABBCC") && first.contains(r#"w:w="100""#)
    );
    for cell in table.rows.iter().flat_map(|r| &r.cells).skip(1) {
        assert!(!text[cell.xml_range.clone()].contains("Retained"));
    }
}

#[test]
fn theme_font_families_use_settings_languages_and_later_literal_overrides() {
    let bytes = story_package(
        r#"
      <w:p><w:r><w:rPr><w:rFonts w:asciiTheme="majorAscii" w:hAnsiTheme="minorHAnsi" w:eastAsiaTheme="majorEastAsia" w:cstheme="minorBidi" w:cs="Unused"/></w:rPr><w:t>Font test</w:t></w:r></w:p>
      <w:p><w:r><w:rPr><w:rFonts w:ascii="Fixed" w:eastAsiaTheme="minorEastAsia" w:eastAsia="East Asian fallback"/></w:rPr><w:t>Direct</w:t></w:r></w:p>
    "#,
    );
    let mut writer = OoxmlWriter::from_bytes(&bytes).unwrap();
    assert!(writer.read_theme_fonts(DOCUMENT).unwrap().is_none());
    let theme = br#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements><a:fontScheme>
        <a:majorFont><a:latin typeface="Major Latin"/><a:ea typeface=""/><a:cs typeface="Major Complex"/><a:font script="Jpan" typeface="Japanese"/><a:font script="Hant" typeface="Traditional"/></a:majorFont>
        <a:minorFont><a:latin typeface="Minor Latin"/><a:ea typeface=""/><a:cs typeface="Minor Complex"/><a:font script="Arab" typeface="Arabic"/></a:minorFont>
    </a:fontScheme></a:themeElements></a:theme>"#;
    writer
        .insert_related_part(
            DOCUMENT,
            "custom/theme.xml",
            theme.to_vec(),
            "application/vnd.openxmlformats-officedocument.theme+xml",
            "customTheme",
            &format!("{OFFICE_REL}/theme"),
        )
        .unwrap();
    let settings = format!(
        r#"<w:settings xmlns:w="{W}"><w:themeFontLang w:val="ja-JP" w:eastAsia="zh-HK" w:bidi="ar-SA"/></w:settings>"#
    );
    writer
        .insert_related_part(
            DOCUMENT,
            "word/settings.xml",
            settings.into_bytes(),
            "application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml",
            "settings",
            &format!("{OFFICE_REL}/settings"),
        )
        .unwrap();
    let fonts = writer.read_theme_fonts(DOCUMENT).unwrap().unwrap();
    let paragraphs = writer.resolve_formatting(DOCUMENT, DOCUMENT).unwrap();
    let first = fonts.resolve_run(&paragraphs[0].runs[0].properties);
    assert_eq!(first.ascii.as_deref(), Some("Japanese"));
    assert_eq!(first.high_ansi.as_deref(), Some("Minor Latin"));
    assert_eq!(first.east_asia.as_deref(), Some("Traditional"));
    assert_eq!(first.complex_script.as_deref(), Some("Arabic"));
    let second = fonts.resolve_run(&paragraphs[1].runs[0].properties);
    assert_eq!(second.ascii.as_deref(), Some("Fixed"));
    assert_eq!(second.east_asia.as_deref(), Some("East Asian fallback"));
}

#[test]
fn explicit_conditions_apply_at_row_cell_and_paragraph_scope() {
    let bytes = story_package(
        r#"
      <w:tbl><w:tblPr><w:tblStyle w:val="Conditional"/><w:tblLook w:val="0600"/></w:tblPr>
        <w:tr><w:trPr><w:cnfStyle w:val="100000000000"/></w:trPr>
          <w:tc><w:tcPr><w:cnfStyle w:val="001000000000"/></w:tcPr>
            <w:p><w:r><w:t>Cell</w:t></w:r></w:p>
            <w:p><w:pPr><w:cnfStyle w:val="000000000000" w:lastColumn="1" w:firstRow="0"/></w:pPr>
              <w:r><w:t>Explicit paragraph</w:t></w:r><w:r><w:rPr><w:color w:val="DDDDDD"/></w:rPr><w:t>Direct</w:t></w:r>
            </w:p>
          </w:tc>
        </w:tr>
      </w:tbl>
    "#,
    );
    let mut writer = OoxmlWriter::from_bytes(&bytes).unwrap();
    let styles = format!(
        r#"<w:styles xmlns:w="{W}">
      <w:style w:type="table" w:styleId="Conditional">
        <w:tblStylePr w:type="firstRow"><w:rPr><w:color w:val="111111"/></w:rPr></w:tblStylePr>
        <w:tblStylePr w:type="lastCol"><w:rPr><w:color w:val="222222"/></w:rPr></w:tblStylePr>
        <w:tblStylePr w:type="nwCell"><w:rPr><w:color w:val="333333"/></w:rPr><w:tcPr><w:shd w:fill="F0F0F0"/></w:tcPr></w:tblStylePr>
      </w:style>
    </w:styles>"#
    );
    writer
        .insert_related_part(
            DOCUMENT,
            "custom/styles.xml",
            styles.into_bytes(),
            STYLES_TYPE,
            "styles",
            &format!("{OFFICE_REL}/styles"),
        )
        .unwrap();
    let resolved = writer.resolve_formatting(DOCUMENT, DOCUMENT).unwrap();
    let color = |p: usize, r: usize| {
        resolved[p].runs[r]
            .properties
            .get("color")
            .and_then(|v| v.attribute("val"))
    };
    assert_eq!(color(0, 0), Some("333333"));
    assert_eq!(color(1, 0), Some("222222"));
    assert_eq!(color(1, 1), Some("DDDDDD"));
    for p in &resolved {
        assert_eq!(
            p.cell_properties
                .as_ref()
                .unwrap()
                .get("shd")
                .unwrap()
                .attribute("fill"),
            Some("F0F0F0")
        );
    }
}

#[test]
fn numbering_style_links_choose_bound_levels_and_respect_outer_overrides() {
    let bytes = story_package(
        r#"
      <w:p><w:pPr><w:pStyle w:val="Heading"/></w:pPr><w:r><w:t>From level binding</w:t></w:r></w:p>
      <w:p><w:pPr><w:pStyle w:val="Heading"/><w:numPr><w:ilvl w:val="0"/></w:numPr></w:pPr><w:r><w:t>Direct level</w:t></w:r></w:p>
      <w:p><w:pPr><w:pStyle w:val="Heading"/><w:numPr><w:numId w:val="0"/></w:numPr></w:pPr><w:r><w:t>Disabled</w:t></w:r></w:p>
      <w:p><w:pPr><w:numPr><w:numId w:val="12"/></w:numPr></w:pPr><w:r><w:t>Provider resource</w:t></w:r></w:p>
    "#,
    );
    let mut writer = OoxmlWriter::from_bytes(&bytes).unwrap();
    let styles = format!(
        r#"<w:styles xmlns:w="{W}">
       <w:style w:type="paragraph" w:styleId="Heading"><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="7"/></w:numPr></w:pPr></w:style>
       <w:style w:type="numbering" w:styleId="Linked"><w:basedOn w:val="NumberingBase"/></w:style>
       <w:style w:type="numbering" w:styleId="NumberingBase"><w:pPr><w:numPr><w:numId w:val="0008"/></w:numPr></w:pPr></w:style>
       <w:style w:type="numbering" w:styleId="Provider"/>
    </w:styles>"#
    );
    let numbering = format!(
        r#"<w:numbering xmlns:w="{W}">
      <w:abstractNum w:abstractNumId="1"><w:numStyleLink w:val="Linked"/></w:abstractNum>
      <w:abstractNum w:abstractNumId="2"><w:styleLink w:val="Linked"/>
          <w:lvl w:ilvl="0"><w:pPr><w:ind w:left="100"/></w:pPr></w:lvl>
          <w:lvl w:ilvl="2"><w:pStyle w:val="Heading"/><w:pPr><w:ind w:left="200"/></w:pPr></w:lvl>
      </w:abstractNum>
      <w:abstractNum w:abstractNumId="3"><w:numStyleLink w:val="Provider"/></w:abstractNum>
      <w:abstractNum w:abstractNumId="4"><w:styleLink w:val="Provider"/><w:lvl w:ilvl="0"><w:pPr><w:ind w:left="600"/></w:pPr></w:lvl></w:abstractNum>
      <w:num w:numId="7"><w:abstractNumId w:val="1"/><w:lvlOverride w:ilvl="2"><w:lvl w:ilvl="2"><w:pStyle w:val="Heading"/><w:pPr><w:ind w:left="300"/></w:pPr><w:rPr><w:b/></w:rPr></w:lvl></w:lvlOverride></w:num>
      <w:num w:numId="8"><w:abstractNumId w:val="2"/><w:lvlOverride w:ilvl="0"><w:lvl w:ilvl="0"><w:pPr><w:ind w:left="400"/></w:pPr></w:lvl></w:lvlOverride></w:num>
      <w:num w:numId="12"><w:abstractNumId w:val="3"/></w:num>
    </w:numbering>"#
    );
    writer
        .insert_related_part(
            DOCUMENT,
            "custom/styles.xml",
            styles.into_bytes(),
            STYLES_TYPE,
            "styles",
            &format!("{OFFICE_REL}/styles"),
        )
        .unwrap();
    writer
        .insert_related_part(
            DOCUMENT,
            "custom/numbering.xml",
            numbering.into_bytes(),
            NUMBERING_TYPE,
            "numbering",
            &format!("{OFFICE_REL}/numbering"),
        )
        .unwrap();
    let resolved = writer.resolve_formatting(DOCUMENT, DOCUMENT).unwrap();
    let left: Vec<_> = resolved
        .iter()
        .map(|p| p.properties.get("ind").and_then(|i| i.attribute("left")))
        .collect();
    assert_eq!(left, [Some("300"), Some("400"), None, Some("600")]);
    assert_eq!(
        resolved[0]
            .numbering_mark
            .get("b")
            .unwrap()
            .attribute("val"),
        Some("1")
    );
    writer
        .edit_xml_element(
            "custom/styles.xml",
            |n| n.has_tag_name((W, "numId")) && n.attribute((W, "val")) == Some("0008"),
            |s| s.replace("0008", "7"),
        )
        .unwrap();
    assert!(
        writer
            .resolve_formatting(DOCUMENT, DOCUMENT)
            .unwrap_err()
            .to_string()
            .contains("cyclic numbering")
    );
}

#[test]
fn section_header_footers_follow_page_variants_and_preserve_shared_parts() {
    use wpsio::HeaderFooterSlot::{
        DefaultFooter, DefaultHeader, EvenHeader, FirstFooter, FirstHeader,
    };

    let rs = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let body = format!(
        r#"<w:document xmlns:w="{W}" xmlns:r="{rs}" xmlns:x="urn:wps"><w:body>
        <w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="odd"/>
        <w:headerReference w:type="first" r:id="first"/><w:footerReference w:type="default" r:id="foot"/>
        <w:footerReference w:type="first" r:id="foot"/><w:titlePg/><w:sectPrChange w:id="3">
        <w:sectPr><w:headerReference w:type="even" r:id="obsolete"/></w:sectPr>
        </w:sectPrChange></w:sectPr></w:pPr></w:p>
        <w:p><w:pPr><w:sectPr><w:headerReference w:type="even" r:id="even" x:keep="yes"/>
        <w:titlePg w:val="false"/></w:sectPr></w:pPr></w:p>
        <w:p/><w:sectPr><w:titlePg/><x:extension/></w:sectPr></w:body></w:document>"#
    );
    let rels = format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
        <Relationship Id="odd" Type="{rs}/header" Target="stories/odd.xml"/>
        <Relationship Id="first" Type="{rs}/header" Target="stories/first.xml"/>
        <Relationship Id="even" Type="{rs}/header" Target="stories/even.xml"/>
        <Relationship Id="foot" Type="{rs}/footer" Target="stories/foot.xml"/>
        <Relationship Id="settings" Type="{rs}/settings" Target="options.xml"/>
        </Relationships>"#
    );
    let hdr = format!(r#"<w:hdr xmlns:w="{W}"><w:p><w:r><w:t>Header</w:t></w:r></w:p></w:hdr>"#);
    let ftr = format!(r#"<w:ftr xmlns:w="{W}"><w:p><w:fldSimple w:instr="PAGE"/></w:p></w:ftr>"#);
    let settings = format!(r#"<w:settings xmlns:w="{W}"><w:evenAndOddHeaders/></w:settings>"#);
    let mut zip = Zip::from_bytes(&package(styles().into_bytes(), false)).unwrap();
    zip.entries.retain(|entry| entry.name != DOCUMENT);
    zip.entries.extend(
        [
            (DOCUMENT, body.as_bytes()),
            ("word/_rels/document.xml.rels", rels.as_bytes()),
            ("word/options.xml", settings.as_bytes()),
            ("word/stories/odd.xml", hdr.as_bytes()),
            ("word/stories/even.xml", hdr.as_bytes()),
            ("word/stories/first.xml", hdr.as_bytes()),
            ("word/stories/foot.xml", ftr.as_bytes()),
            (
                "word/stories/_rels/odd.xml.rels",
                b"keep story relationships",
            ),
        ]
        .into_iter()
        .map(|(name, bytes)| ZipEntry {
            name: name.into(),
            bytes: bytes.to_vec(),
            directory: false,
        }),
    );
    let input = zip.to_bytes();
    let mut writer = OoxmlWriter::from_bytes(&input).unwrap();
    let sections = writer.read_section_headers(DOCUMENT).unwrap();
    assert_eq!(sections.len(), 3);
    assert_eq!(
        sections[0].for_page(true, true).0.unwrap().relationship_id,
        "first"
    );
    assert!(sections[0].for_page(false, true).0.is_none());
    assert_eq!(
        sections[1].for_page(true, true).0.unwrap().relationship_id,
        "even"
    );
    assert_eq!(
        sections[1]
            .for_page(false, false)
            .1
            .unwrap()
            .relationship_id,
        "foot"
    );
    assert!(sections[2].declared(DefaultHeader).is_none());
    assert_eq!(
        sections[2].effective(FirstHeader).unwrap().relationship_id,
        "first"
    );
    assert_eq!(
        sections[2].effective(FirstFooter).unwrap().relationship_id,
        "foot"
    );
    assert_eq!(
        sections[2]
            .effective(DefaultFooter)
            .unwrap()
            .relationship_id,
        "foot"
    );
    assert_eq!(writer.to_bytes().unwrap(), input);

    assert!(
        writer
            .set_section_header(DOCUMENT, 1, EvenHeader, Some("foot"))
            .is_err()
    );
    assert!(
        writer
            .insert_section_header(
                DOCUMENT,
                9,
                DefaultFooter,
                "word/new.xml",
                "new",
                ftr.as_bytes().to_vec(),
            )
            .is_err()
    );
    assert_eq!(writer.to_bytes().unwrap(), input);

    writer
        .set_section_header(DOCUMENT, 1, EvenHeader, Some("odd"))
        .unwrap();
    assert!(
        String::from_utf8_lossy(&writer.read_part(DOCUMENT).unwrap())
            .contains(r#"r:id="odd" x:keep="yes""#)
    );
    writer
        .set_section_header(DOCUMENT, 1, EvenHeader, None)
        .unwrap();
    writer
        .insert_section_header(
            DOCUMENT,
            2,
            DefaultFooter,
            "word/new.xml",
            "new",
            ftr.as_bytes().to_vec(),
        )
        .unwrap();
    let result = writer.to_bytes().unwrap();
    let reopened = OoxmlWriter::from_bytes(&result).unwrap();
    let sections = reopened.read_section_headers(DOCUMENT).unwrap();
    assert!(sections[1].for_page(true, true).0.is_none());
    assert_eq!(
        sections[2].declared(DefaultFooter).unwrap().part,
        "word/new.xml"
    );
    assert_eq!(
        sections[0].effective(DefaultFooter).unwrap().part,
        "word/stories/foot.xml"
    );
    assert_eq!(
        reopened
            .read_part("word/stories/foot.xml")
            .unwrap()
            .as_ref(),
        ftr.as_bytes()
    );
    assert_eq!(
        reopened
            .read_part("word/stories/_rels/odd.xml.rels")
            .unwrap()
            .as_ref(),
        b"keep story relationships"
    );
    let changed_doc = reopened.read_part(DOCUMENT).unwrap();
    let changed_doc = String::from_utf8_lossy(&changed_doc);
    assert!(changed_doc.contains(r#"r:id="obsolete""#));
    assert!(changed_doc.contains("<x:extension/>"));
}

#[test]
fn section_header_toggles_create_missing_settings_and_keep_dormant_references() {
    use wpsio::HeaderFooterSlot::DefaultHeader;
    let input = package(styles().into_bytes(), false);
    let mut writer = OoxmlWriter::from_bytes(&input).unwrap();
    let mut document = String::from_utf8(writer.read_part(DOCUMENT).unwrap().into_owned()).unwrap();
    document = document.replace("<w:sectPr><w:pgMar w:left=\"1440\"/></w:sectPr>", "");
    writer
        .replace_part(DOCUMENT, document.into_bytes())
        .unwrap();
    writer.set_first_page_headers(DOCUMENT, 0, true).unwrap();
    writer.set_even_page_headers(DOCUMENT, true).unwrap();
    writer
        .insert_section_header(
            DOCUMENT,
            0,
            DefaultHeader,
            "word/wps-header.xml",
            "rIdNewStory",
            format!("<w:hdr xmlns:w=\"{W}\"><w:p/></w:hdr>").into_bytes(),
        )
        .unwrap();
    let sections = writer.read_section_headers(DOCUMENT).unwrap();
    assert!(sections[0].different_first_page && sections[0].different_even_pages);
    assert!(sections[0].for_page(true, false).0.is_none());
    writer.set_first_page_headers(DOCUMENT, 0, false).unwrap();
    writer.set_even_page_headers(DOCUMENT, false).unwrap();
    let sections = writer.read_section_headers(DOCUMENT).unwrap();
    assert!(!sections[0].different_first_page && !sections[0].different_even_pages);
    assert_eq!(
        sections[0].for_page(true, true).0.unwrap().part,
        "word/wps-header.xml"
    );
    assert!(
        writer
            .relationships(Some(DOCUMENT))
            .unwrap()
            .iter()
            .any(|rel| rel.relationship_type.ends_with("/settings"))
    );
}

#[test]
fn theme_colors_resolve_composed_text_borders_and_shading() {
    use wpsio::WordColor::{Automatic, Rgb};

    let input = story_package(
        r#"<w:p><w:pPr><w:pBdr><w:top w:val="single" w:color="badbad" w:themeColor="accent3" w:themeShade="80"/></w:pBdr>
          <w:shd w:val="pct25" w:color="auto" w:fill="000000" w:themeFill="background1" w:themeFillTint="80"/>
        </w:pPr><w:r><w:t>Theme</w:t></w:r>
        <w:r><w:rPr><w:color w:val="aBcDeF"/></w:rPr><w:t>Direct</w:t></w:r>
        <w:r><w:rPr><w:color w:val="auto" w:themeColor="accent6"/></w:rPr><w:t>Fallback</w:t></w:r>
        </w:p>"#,
    );
    let mut writer = OoxmlWriter::from_bytes(&input).unwrap();
    assert!(writer.read_theme_colors(DOCUMENT).unwrap().is_none());
    let styles = format!(
        r#"<w:styles xmlns:w="{W}"><w:docDefaults><w:rPrDefault><w:rPr>
          <w:color w:val="111111" w:themeColor="text1" w:themeTint="99" w:themeShade="00"/>
        </w:rPr></w:rPrDefault></w:docDefaults></w:styles>"#,
    );
    let settings = format!(
        r#"<w:settings xmlns:w="{W}"><w:clrSchemeMapping w:t1="accent2" w:bg1="dark1" w:accent3="dark2"/></w:settings>"#,
    );
    let drawing_ns = "http://purl.oclc.org/ooxml/drawingml/main";
    let theme = format!(
        r#"<a:theme xmlns:a="{drawing_ns}"><a:themeElements><a:clrScheme name="Test">
          <a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1>
          <a:lt1><a:sysClr val="window" lastClr="FFFFFF"/></a:lt1>
          <a:dk2><a:hslClr hue="7200000" sat="100000" lum="50000"/></a:dk2>
          <a:lt2><a:scrgbClr r="0" g="50%" b="100000"/></a:lt2>
          <a:accent2><a:srgbClr val="4F81BD"/></a:accent2>
          <a:accent1><a:srgbClr val="808080"><a:hue val="7200000"/><a:sat val="100000"/></a:srgbClr></a:accent1>
          <a:accent4><a:srgbClr val="FF0000"><a:hueOff val="7200000"/><a:lumMod val="50000"/></a:srgbClr></a:accent4>
          <a:accent5><a:srgbClr val="000000"><a:tint val="50000"/><a:shade val="50000"/><a:greenOff val="25000"/></a:srgbClr></a:accent5>
          <a:accent6><a:srgbClr val="ABCDEF"><a:alpha val="50000"/><a:alphaMod val="50000"/></a:srgbClr></a:accent6>
        </a:clrScheme></a:themeElements></a:theme>"#,
    );
    for (path, xml, part_type, role) in [
        ("custom/style.xml", styles, STYLES_TYPE, "styles"),
        (
            "custom/settings.xml",
            settings,
            "application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml",
            "settings",
        ),
        (
            "custom/palette.xml",
            theme,
            "application/vnd.openxmlformats-officedocument.theme+xml",
            "theme",
        ),
    ] {
        writer
            .insert_related_part(
                DOCUMENT,
                path,
                xml.into_bytes(),
                part_type,
                role,
                &format!("{OFFICE_REL}/{role}"),
            )
            .unwrap();
    }
    let result = writer.to_bytes().unwrap();
    let writer = OoxmlWriter::from_bytes(&result).unwrap();
    assert_eq!(writer.to_bytes().unwrap(), result);
    let colors = writer.read_theme_colors(DOCUMENT).unwrap().unwrap();
    assert_eq!(colors.resolve_selector("accent1"), Some([1, 255, 1]));
    assert_eq!(colors.resolve_selector("accent4"), Some([0, 128, 0]));
    assert_eq!(colors.resolve_selector("accent5"), Some([64, 128, 64]));
    assert_eq!(
        colors.resolve_swatch("accent6"),
        Some(wpsio::ThemeSwatch {
            rgb: [0xab, 0xcd, 0xef],
            alpha: 64
        })
    );

    assert_eq!(colors.resolve_selector("dark1"), Some([0, 0, 0]));
    assert_eq!(colors.resolve_selector("lt1"), Some([255, 255, 255]));
    assert_eq!(colors.resolve_selector("light2"), Some([0, 188, 255]));
    let paragraphs = writer.resolve_formatting(DOCUMENT, DOCUMENT).unwrap();
    let paragraph = &paragraphs[0];
    assert_eq!(
        colors.resolve_run(&paragraph.runs[0].properties),
        Some(Rgb([0x95, 0xb3, 0xd7]))
    );
    assert_eq!(
        colors.resolve_run(&paragraph.runs[1].properties),
        Some(Rgb([0xab, 0xcd, 0xef]))
    );
    assert_eq!(
        colors.resolve_run(&paragraph.runs[2].properties),
        Some(Automatic)
    );
    let border = &paragraph.properties.get("pBdr").unwrap().children[0];
    assert_eq!(colors.resolve_foreground(border), Some(Rgb([0, 128, 0])));
    let shading = paragraph.properties.get("shd").unwrap();
    assert_eq!(colors.resolve_foreground(shading), Some(Automatic));
    assert_eq!(
        colors.resolve_shading_fill(shading),
        Some(Rgb([127, 127, 127]))
    );
}

#[test]
fn table_and_row_styles_cascade_with_exceptions_and_disable_zero_width_bands() {
    let input = story_package(
        r#"
      <w:tbl><w:tblPr><w:tblStyle w:val="Report"/><w:tblLook w:firstRow="1"/>
        <w:tblBorders><w:bottom w:val="double"/></w:tblBorders></w:tblPr>
        <w:tr><w:trPr><w:trHeight w:val="480"/></w:trPr><w:tc><w:p><w:r/></w:p></w:tc></w:tr>
        <w:tr><w:tblPrEx><w:tblBorders><w:top w:val="dotted"/></w:tblBorders></w:tblPrEx>
          <w:trPr><w:cnfStyle w:firstRow="1"/><w:cantSplit w:val="0"/></w:trPr><w:tc><w:p/></w:tc></w:tr>
        <w:tr><w:tc><w:p/></w:tc></w:tr>
      </w:tbl>
      <w:tbl><w:tblPr><w:tblStyle w:val="Report"/><w:tblLook w:val="0020" w:noVBand="1"/></w:tblPr>
        <w:tr><w:tc><w:p/></w:tc></w:tr>
      </w:tbl>
    "#,
    );
    let style = format!(
        r#"<w:styles xmlns:w="{W}"><w:style w:type="table" w:styleId="Base">
      <w:tblPr><w:tblBorders><w:top w:val="single"/></w:tblBorders><w:tblStyleRowBandSize w:val="0"/></w:tblPr>
      <w:trPr><w:trHeight w:val="200"/><w:hidden/></w:trPr></w:style>
      <w:style w:type="table" w:styleId="Report"><w:basedOn w:val="Base"/>
        <w:tblStylePr w:type="firstRow"><w:trPr><w:cantSplit/><w:tblHeader/></w:trPr>
          <w:tcPr><w:shd w:fill="EEFFFF"/></w:tcPr>
        </w:tblStylePr>
        <w:tblStylePr w:type="band1Horz"><w:trPr><w:trHeight w:val="900"/></w:trPr></w:tblStylePr>
      </w:style></w:styles>"#
    );
    let mut writer = OoxmlWriter::from_bytes(&input).unwrap();
    writer
        .insert_related_part(
            DOCUMENT,
            "custom/table-styles.xml",
            style.into_bytes(),
            STYLES_TYPE,
            "styles",
            &format!("{OFFICE_REL}/styles"),
        )
        .unwrap();
    let grid = writer.read_tables(DOCUMENT).unwrap();
    let tables = writer.resolve_table_formatting(DOCUMENT, DOCUMENT).unwrap();
    let first = &tables[0];
    assert_eq!(first.xml_range, grid[0].xml_range);
    let val = |props: &wpsio::WordProperties, name| {
        props
            .get(name)
            .and_then(|p| p.attribute("val"))
            .map(str::to_owned)
    };
    assert_eq!(
        val(&first.rows[0].properties, "trHeight").as_deref(),
        Some("480")
    );
    assert_eq!(first.rows[1].xml_range, grid[0].rows[1].xml_range);
    assert!(first.rows[0].properties.get("hidden").is_none());
    assert!(first.rows[0].properties.get("tblHeader").is_some());
    assert!(first.rows[1].properties.get("tblHeader").is_some());
    assert_eq!(
        val(&first.rows[1].properties, "cantSplit").as_deref(),
        Some("0")
    );
    assert_eq!(
        val(&first.rows[2].properties, "trHeight").as_deref(),
        Some("200")
    );
    assert!(first.rows[2].properties.get("tblHeader").is_none());
    assert!(tables[1].rows[0].properties.get("tblHeader").is_none());
    let borders = &first.rows[1]
        .table_properties
        .get("tblBorders")
        .unwrap()
        .children;
    assert_eq!(
        borders
            .iter()
            .map(|p| p.attribute("val").unwrap())
            .collect::<Vec<_>>(),
        ["dotted", "double"]
    );
    let paragraphs = writer.resolve_formatting(DOCUMENT, DOCUMENT).unwrap();
    assert!(
        paragraphs[1]
            .cell_properties
            .as_ref()
            .unwrap()
            .get("shd")
            .is_some()
    );
}

#[test]
fn numbering_labels_track_linked_instances_and_section_restarts() {
    use wpsio::ListSuffix;

    let item = |id, level| {
        format!(
            r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="{id}"/></w:numPr></w:pPr><w:r><w:t>Item</w:t></w:r></w:p>"#
        )
    };
    let mut body = [(8, 0), (8, 1), (8, 1), (8, 0), (8, 1), (9, 0), (8, 1)]
        .into_iter()
        .map(|(id, level)| item(id, level))
        .collect::<String>();
    body.push_str(&format!(r#"<w:del w:id="1">{}</w:del>"#, item(8, 1)));
    body.push_str(&item(8, 1));
    body.push_str("<w:p><w:pPr><w:sectPr/></w:pPr></w:p>");
    for (id, level) in [
        (9, 0),
        (8, 1),
        (8, 0),
        (8, 2),
        (8, 1),
        (8, 2),
        (8, 0),
        (8, 2),
        (8, 3),
        (8, 4),
        (8, 5),
        (8, 6),
        (8, 7),
        (8, 8),
    ] {
        body.push_str(&item(id, level));
    }
    let input = story_package(&body);
    let mut writer = OoxmlWriter::from_bytes(&input).unwrap();
    let numbering = format!(
        r#"<w:numbering xmlns:w="{W}" xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml"
          xmlns:r="{OFFICE_REL}" xmlns:v="urn:schemas-microsoft-com:vml">
        <w:numPicBullet w:numPicBulletId="91"><w:pict><v:shape style="width:12pt;height:12pt"><v:imagedata r:id="bulletImage"/></v:shape></w:pict></w:numPicBullet>
        <w:abstractNum w:abstractNumId="10" w15:restartNumberingAfterBreak="1"><w:numStyleLink w:val="Region"/></w:abstractNum>
        <w:abstractNum w:abstractNumId="20"><w:styleLink w:val="Region"/>
         <w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="lowerRoman"/><w:lvlText w:val="%1"/><w:suff w:val="nothing"/></w:lvl>
         <w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="lowerLetter"/><w:lvlRestart w:val="0"/><w:lvlText w:val="%1.%2"/><w:suff w:val="space"/></w:lvl>
         <w:lvl w:ilvl="2"><w:start w:val="1"/><w:numFmt w:val="lowerRoman"/><w:lvlRestart w:val="1"/><w:isLgl/><w:lvlText w:val="%1.%2.%3%9"/></w:lvl>
         <w:lvl w:ilvl="3"><w:start w:val="12"/><w:numFmt w:val="chineseCounting"/><w:lvlText w:val="第%4项"/></w:lvl>
         <w:lvl w:ilvl="4"><w:numFmt w:val="bullet"/><w:lvlText w:val="•"/><w:lvlPicBulletId w:val="91"/><w:lvlJc w:val="center"/></w:lvl>
         <w:lvl w:ilvl="5"><w:start w:val="27"/><w:numFmt w:val="upperLetter"/><w:lvlText w:val="%6"/></w:lvl>
         <w:lvl w:ilvl="6"><w:numFmt w:val="custom" w:format="x"/><w:lvlText w:val="%7"/></w:lvl>
         <w:lvl w:ilvl="7"><w:start w:val="3"/><w:numFmt w:val="decimalEnclosedCircle"/><w:lvlText w:val="%8"/></w:lvl>
         <w:lvl w:ilvl="8"><w:start w:val="11"/><w:numFmt w:val="decimalEnclosedCircleChinese"/><w:lvlText w:val="%9"/></w:lvl>
        </w:abstractNum>
        <w:num w:numId="8"><w:abstractNumId w:val="10"/>
         <w:lvlOverride w:ilvl="0"><w:startOverride w:val="4"/></w:lvlOverride>
         <w:lvlOverride w:ilvl="1"><w:startOverride w:val="2"/></w:lvlOverride>
         <w:lvlOverride w:ilvl="2"><w:lvl w:ilvl="2"><w:start w:val="1"/><w:numFmt w:val="lowerRoman"/><w:lvlRestart w:val="0"/><w:isLgl/><w:lvlText w:val="%1.%2.%3%9"/></w:lvl></w:lvlOverride>
        </w:num>
        <w:num w:numId="9"><w:abstractNumId w:val="20"/></w:num>
        </w:numbering>"#
    );
    writer
        .insert_related_part(
            DOCUMENT,
            "word/numbering.xml",
            numbering.into_bytes(),
            NUMBERING_TYPE,
            "numbering",
            &format!("{OFFICE_REL}/numbering"),
        )
        .unwrap();
    writer
        .insert_related_part(
            "word/numbering.xml",
            "custom/bullet.png",
            vec![0x89, 0x50, 0x4e, 0x47],
            "image/png",
            "bulletImage",
            &format!("{OFFICE_REL}/image"),
        )
        .unwrap();
    let output = writer.to_bytes().unwrap();
    let writer = OoxmlWriter::from_bytes(&output).unwrap();
    let full = writer.resolve_story_formatting(DOCUMENT, DOCUMENT).unwrap();
    assert_eq!(
        full.paragraphs,
        writer.resolve_formatting(DOCUMENT, DOCUMENT).unwrap()
    );
    let labels = &full.numbering;
    assert_eq!(
        labels
            .iter()
            .map(|label| label.text.as_deref())
            .collect::<Vec<_>>(),
        [
            Some("iv"),
            Some("iv.b"),
            Some("iv.c"),
            Some("v"),
            Some("v.d"),
            Some("i"),
            Some("v.e"),
            Some("v.f"),
            Some("ii"),
            Some("iv.b"),
            Some("v"),
            Some("5.2.1"),
            Some("v.c"),
            Some("5.3.2"),
            Some("vi"),
            Some("6.3.1"),
            Some("第十二项"),
            Some("•"),
            Some("AA"),
            None,
            Some("③"),
            Some("11"),
        ],
    );
    assert_eq!(labels[0].suffix, ListSuffix::Nothing);
    assert_eq!(labels[1].suffix, ListSuffix::Space);
    assert_eq!(labels[11].suffix, ListSuffix::Tab);
    assert_eq!(labels[17].picture_bullet_id, Some(91));
    assert_eq!(labels[17].justification.as_deref(), Some("center"));
    assert_eq!(labels[17].number, None);
    assert_eq!(labels[0].number, Some(4));
    let pictures = writer.read_picture_bullets(DOCUMENT).unwrap();
    assert_eq!(pictures[0].id, 91);
    assert_eq!(pictures[0].part, "word/numbering.xml");
    assert!(pictures[0].xml.contains("width:12pt"));
    assert_eq!(
        pictures[0].resources[0].target,
        wpsio::RelationshipTarget::Internal {
            part: "custom/bullet.png".into(),
            fragment: None,
        }
    );
    assert_eq!(labels[19].number_format, "custom");
    assert_eq!(labels[19].template, "%7");
    assert!(
        full.paragraphs
            .iter()
            .any(|p| p.xml_range == labels[4].xml_range)
    );
    assert_eq!(writer.to_bytes().unwrap(), output);
}

#[test]
fn edits_implicit_grid_and_legacy_horizontal_merge_without_losing_surviving_cells() {
    let input = story_package(
        r#"
        <w:tbl><w:tblPr/><w:tr>
        <w:tc><w:tcPr><w:tcW w:type="dxa" w:w="100"/><w:hMerge w:val="restart"/></w:tcPr><w:p><w:r><w:t>Origin</w:t></w:r></w:p></w:tc>
        <w:tc><w:tcPr><w:hMerge/><w:shd w:fill="FFA000"/></w:tcPr><w:p><w:r><w:t>Continuation</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>Unrelated</w:t></w:r></w:p></w:tc>
        </w:tr></w:tbl>
        <w:tbl><w:tblGrid/><w:tr><w:tc><w:p/></w:tc><w:tc><w:p/></w:tc></w:tr></w:tbl>
        <w:tbl><w:tblGrid><w:gridCol w:w="80"/></w:tblGrid><w:tr>
        <w:tc><w:p/></w:tc><w:tc><w:p/></w:tc><w:tc><w:p/></w:tc></w:tr></w:tbl>
    "#,
    );
    let mut writer = OoxmlWriter::from_bytes(&input).unwrap();
    writer.insert_table_columns(DOCUMENT, 0, 1, &[200]).unwrap();
    let tables = writer.read_tables(DOCUMENT).unwrap();
    assert_eq!(tables[0].grid_widths, [Some(100), Some(200), None, None]);
    assert_eq!(tables[0].rows[0].cells[0].column_span, 3);
    writer.delete_table_columns(DOCUMENT, 0, 0..2).unwrap();
    let tables = writer.read_tables(DOCUMENT).unwrap();
    assert_eq!(tables[0].rows[0].cells[0].column_span, 1);
    let output = writer.read_part(DOCUMENT).unwrap();
    let xml = std::str::from_utf8(&output).unwrap();
    assert!(xml.contains(r#"<w:hMerge w:val="restart"/><w:shd w:fill="FFA000"/>"#));
    assert!(xml.contains("Continuation") && xml.contains("Unrelated"));
    assert!(!xml.contains("Origin"));
    writer.insert_table_columns(DOCUMENT, 1, 2, &[50]).unwrap();
    writer.delete_table_columns(DOCUMENT, 2, 1..2).unwrap();
    let tables = writer.read_tables(DOCUMENT).unwrap();
    assert_eq!(tables[1].grid_widths, [None, None, Some(50)]);
    assert_eq!(tables[2].grid_widths, [Some(80), None]);

    let mut writer = OoxmlWriter::from_bytes(&input).unwrap();
    writer
        .split_table_cell(
            DOCUMENT,
            wpsio::TableCellAddress {
                table: 0,
                row: 0,
                cell: 1,
            },
        )
        .unwrap();
    let tables = writer.read_tables(DOCUMENT).unwrap();
    assert!(
        tables[0].rows[0]
            .cells
            .iter()
            .all(|cell| cell.column_span == 1 && cell.merged_into.is_none())
    );
    let output = writer.read_part(DOCUMENT).unwrap();
    let xml = std::str::from_utf8(&output).unwrap();
    assert!(xml.contains("Origin") && xml.contains("Continuation") && xml.contains("FFA000"));
    assert!(!xml.contains("hMerge"));
}

#[test]
fn parses_ruby_anchors_and_contour_wrap_without_changing_package() {
    use wpsio::float_layout::{EmuRect, WrapMode, wrap_line};
    use wpsio::text_layout::line_breaks;

    let wp = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
    let anchor = |wrap: &str| {
        format!(
            r#"<w:drawing><wp:anchor xmlns:wp="{wp}" simplePos="0" distL="100">
      <wp:positionH relativeFrom="column"><wp:posOffset>2000</wp:posOffset></wp:positionH>
      <wp:positionV relativeFrom="paragraph"><wp:align>top</wp:align></wp:positionV>
      <wp:extent cx="3000" cy="3000"/><wp:docPr id="4" name="Shape"/>{wrap}</wp:anchor></w:drawing>"#
        )
    };
    let polygon = r#"<wp:wrapPolygon><wp:start x="0" y="0"/><wp:lineTo x="7200" y="0"/>
      <wp:lineTo x="7200" y="14400"/><wp:lineTo x="14400" y="14400"/><wp:lineTo x="14400" y="0"/>
      <wp:lineTo x="21600" y="0"/><wp:lineTo x="21600" y="21600"/><wp:lineTo x="0" y="21600"/></wp:wrapPolygon>"#;
    let word = format!(
        r#"<w:p><w:r><w:rPr><w:eastAsianLayout w:combine="1" w:combineBrackets="round"/><w:rtl/></w:rPr>
      <w:ruby><w:rubyPr><w:rubyAlign w:val="center"/><w:hps w:val="10"/><w:lid w:val="zh-CN"/></w:rubyPr>
        <w:rt><w:r><w:t>hàn</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>汉</w:t></w:r></w:rubyBase></w:ruby>
      {}{}{}{}</w:r></w:p>"#,
        anchor(r#"<wp:wrapSquare wrapText="bothSides" distR="200"/>"#),
        anchor(&format!(
            r#"<wp:wrapThrough wrapText="bothSides">{polygon}</wp:wrapThrough>"#
        )),
        anchor(&format!(
            r#"<wp:wrapTight wrapText="bothSides">{polygon}</wp:wrapTight>"#
        )),
        anchor("<wp:wrapTopAndBottom/>"),
    );
    let input = story_package(&word);
    let writer = OoxmlWriter::from_bytes(&input).unwrap();
    let ruby = writer.read_ruby_annotations(DOCUMENT).unwrap();
    assert_eq!((&*ruby[0].base, &*ruby[0].annotation), ("汉", "hàn"));
    assert_eq!(ruby[0].annotation_half_points, Some(10));
    let paragraphs = writer.resolve_formatting(DOCUMENT, DOCUMENT).unwrap();
    let properties = paragraphs[0].runs[0].complex_text();
    assert!(properties.combine && properties.right_to_left);
    assert_eq!(properties.combine_brackets.as_deref(), Some("round"));

    let objects = writer.read_floating_anchors(DOCUMENT).unwrap();
    let frame = EmuRect {
        left: 0,
        top: 0,
        right: 10_000,
        bottom: 10_000,
    };
    let spans = |index: usize| {
        let placed = objects
            .get(index)
            .and_then(|object| object.place(frame, frame, true))
            .unwrap();
        wrap_line(0..10_000, 100..1000, &[placed])
    };
    assert_eq!(objects[0].mode, WrapMode::Square);
    assert_eq!(
        objects[0].paragraph_range,
        Some(paragraphs[0].xml_range.clone())
    );
    assert_eq!(spans(0), [0..1900, 5200..10_000]);
    assert_eq!(spans(1), [0..1900, 3000..3900, 5000..10_000]);
    assert_eq!(spans(2), [0..1900, 5000..10_000]);
    assert!(spans(3).is_empty());
    let cuts = line_breaks("中国\nالعربية");
    assert!(
        cuts.iter()
            .any(|cut| cut.byte == "中".len() && !cut.mandatory)
    );
    assert!(
        cuts.iter()
            .any(|cut| cut.byte == "中国\n".len() && cut.mandatory)
    );
    assert_eq!(writer.to_bytes().unwrap(), input);
}

#[test]
fn paginates_measured_paragraphs_with_widow_keeps_columns_and_odd_sections() {
    use wpsio::page_layout::{
        EMU_PER_TWIP, FlowBreak, MeasuredLine, MeasuredParagraph, MeasuredSection, PageFlow,
        SectionStart, paginate,
    };

    let input = story_package(
        r#"<w:p><w:pPr><w:keepNext/><w:sectPr><w:pgSz w:w="12000" w:h="10000"/>
      <w:pgMar w:left="2000" w:right="2000" w:top="2000" w:bottom="2000"/>
      <w:cols w:num="2" w:space="720"/></w:sectPr></w:pPr><w:r><w:br w:type="column"/></w:r></w:p>
      <w:p><w:r><w:lastRenderedPageBreak/><w:br w:type="page"/></w:r></w:p>
      <w:sectPr><w:type w:val="oddPage"/><w:pgNumType w:start="7"/></w:sectPr>"#,
    );
    let writer = OoxmlWriter::from_bytes(&input).unwrap();
    let setup = writer.read_page_sections(DOCUMENT).unwrap();
    assert_eq!(setup.len(), 2);
    assert_eq!(setup[1].start, SectionStart::OddPage);
    let columns = setup[0].column_rectangles(true).unwrap();
    assert_eq!(columns[0].right - columns[0].left, 3640 * EMU_PER_TWIP);
    assert_eq!(columns[1].left - columns[0].right, 720 * EMU_PER_TWIP);
    let breaks = writer.read_flow_breaks(DOCUMENT).unwrap();
    assert_eq!(
        breaks.iter().map(|x| x.kind).collect::<Vec<_>>(),
        [FlowBreak::Column, FlowBreak::Page]
    );
    let paragraphs = writer.resolve_formatting(DOCUMENT, DOCUMENT).unwrap();
    let keep = paragraphs[0].page_flow();
    assert!(keep.keep_with_next);
    let measured = |lines: &[i64], flow| MeasuredParagraph {
        lines: lines
            .iter()
            .map(|height| MeasuredLine {
                height: height * EMU_PER_TWIP,
                break_before: None,
            })
            .collect(),
        flow,
        before: 0,
        after: 0,
    };
    let section_one = [
        measured(&[2000, 2000], PageFlow::default()),
        measured(&[1500], keep),
        measured(&[1500], PageFlow::default()),
        measured(&[1000, 1000, 1000, 1000], PageFlow::default()),
    ];
    let section_two = [measured(&[300], PageFlow::default())];
    let pages = paginate(&[
        MeasuredSection {
            setup: &setup[0],
            paragraphs: &section_one,
        },
        MeasuredSection {
            setup: &setup[1],
            paragraphs: &section_two,
        },
    ])
    .unwrap();
    assert_eq!(pages.len(), 3);
    assert_eq!(
        pages[0]
            .lines
            .iter()
            .map(|line| (line.paragraph, line.column))
            .collect::<Vec<_>>(),
        [(0, 0), (0, 0), (1, 1), (2, 1), (3, 1), (3, 1)]
    );
    assert_eq!(
        pages[1]
            .lines
            .iter()
            .map(|line| (line.paragraph, line.line))
            .collect::<Vec<_>>(),
        [(3, 2), (3, 3)]
    );
    assert_eq!(pages[2].number, 7);
    assert_eq!(pages[2].lines[0].section, 1);
    let blanks = paginate(&[
        MeasuredSection {
            setup: &setup[0],
            paragraphs: &section_one[..1],
        },
        MeasuredSection {
            setup: &setup[1],
            paragraphs: &section_two,
        },
    ])
    .unwrap();
    assert!(blanks[1].lines.is_empty());
    assert_eq!(blanks[2].number, 7);
}

#[test]
fn oversized_keep_next_chain_starts_fresh_page_and_flows_without_repeated_breaks() {
    use wpsio::page_layout::{
        EMU_PER_TWIP, FlowBreak, MeasuredBlock, MeasuredBlockSection, MeasuredLine,
        MeasuredParagraph, MeasuredSection, PageFlow, PlannedPage, paginate, paginate_blocks,
    };

    let input = story_package(
        r#"<w:p><w:pPr><w:keepNext/></w:pPr><w:r><w:t>Heading</w:t></w:r></w:p>
        <w:sectPr><w:pgSz w:w="12000" w:h="10000"/>
        <w:pgMar w:left="2000" w:right="2000" w:top="2000" w:bottom="2000"/>
        </w:sectPr>"#,
    );
    let writer = OoxmlWriter::from_bytes(&input).unwrap();
    let setup = writer.read_page_sections(DOCUMENT).unwrap();
    assert_eq!(setup.len(), 1);
    let columns = setup[0].column_rectangles(true).unwrap();
    assert_eq!(columns.len(), 1);
    assert_eq!(columns[0].bottom - columns[0].top, 6000 * EMU_PER_TWIP);
    let keep = writer.resolve_formatting(DOCUMENT, DOCUMENT).unwrap()[0].page_flow();
    assert!(keep.keep_with_next);
    let normal = PageFlow::default();
    assert!(normal.widow_control);

    let measured = |heights: &[i64], flow| MeasuredParagraph {
        lines: heights
            .iter()
            .map(|height| MeasuredLine {
                height: height * EMU_PER_TWIP,
                break_before: None,
            })
            .collect(),
        flow,
        before: 0,
        after: 0,
    };
    let prefix = measured(&[5000], normal);
    let heading = measured(&[1000], keep);
    let body = measured(&[1000; 8], normal);
    let trace = |pages: &[PlannedPage]| {
        pages
            .iter()
            .map(|page| {
                page.lines
                    .iter()
                    .map(|line| (line.paragraph, line.line))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    let check = |paragraphs: &[MeasuredParagraph], expected: &[Vec<(usize, usize)>]| {
        let pages = paginate(&[MeasuredSection {
            setup: &setup[0],
            paragraphs,
        }])
        .unwrap();
        assert_eq!(trace(&pages).as_slice(), expected, "paragraph planner");

        let blocks: Vec<_> = paragraphs.iter().map(MeasuredBlock::Paragraph).collect();
        let pages = paginate_blocks(&[MeasuredBlockSection {
            setup: &setup[0],
            blocks: &blocks,
        }])
        .unwrap();
        assert_eq!(trace(&pages.pages).as_slice(), expected, "block planner");
    };

    // The group is 9000 twips, larger than the 6000-twip frame. The
    // heading must start a fresh page with the first part of the long body.
    check(
        &[prefix.clone(), heading.clone(), body.clone()],
        &[
            vec![(0, 0)],
            vec![(1, 0), (2, 0), (2, 1), (2, 2), (2, 3), (2, 4)],
            vec![(2, 5), (2, 6), (2, 7)],
        ],
    );
    // Only the first heading moves; continuing keepNext headings do not
    // each create another page even when the remaining group is oversized.
    check(
        &[
            prefix.clone(),
            heading.clone(),
            heading.clone(),
            body.clone(),
        ],
        &[
            vec![(0, 0)],
            vec![(1, 0), (2, 0), (3, 0), (3, 1), (3, 2), (3, 3)],
            vec![(3, 4), (3, 5), (3, 6), (3, 7)],
        ],
    );
    // Once the whole chain is oversized, a suffix becoming small enough
    // to fit a fresh page must not start another keepNext group. With widow
    // control, H1/H2 and three of five body lines fit the second page, and
    // the remaining pair flows onto the third. The prior draft orphaned H1.
    check(
        &[
            prefix.clone(),
            heading.clone(),
            heading.clone(),
            measured(&[1000; 5], normal),
        ],
        &[
            vec![(0, 0)],
            vec![(1, 0), (2, 0), (3, 0), (3, 1), (3, 2)],
            vec![(3, 3), (3, 4)],
        ],
    );
    // Already at the page top: do not add an empty page.
    check(
        &[heading.clone(), body.clone()],
        &[
            vec![(0, 0), (1, 0), (1, 1), (1, 2), (1, 3), (1, 4)],
            vec![(1, 5), (1, 6), (1, 7)],
        ],
    );
    // A group small enough to fit one fresh page retains its old behavior.
    check(
        &[prefix.clone(), heading.clone(), measured(&[1000; 2], normal)],
        &[vec![(0, 0)], vec![(1, 0), (2, 0), (2, 1)]],
    );
    // An explicit page break before the following paragraph overrides keepNext.
    let mut explicitly_separate = body.clone();
    explicitly_separate.flow.break_before = true;
    let explicit_pages = [
        vec![(0, 0), (1, 0)],
        vec![(2, 0), (2, 1), (2, 2), (2, 3), (2, 4), (2, 5)],
        vec![(2, 6), (2, 7)],
    ];
    check(
        &[prefix.clone(), heading.clone(), explicitly_separate],
        &explicit_pages,
    );
    // A manual break at the start of the follow-up line is likewise not a
    // natural oversized chain: do not move the heading pre-emptively.
    let mut manual_break = body;
    manual_break.lines[0].break_before = Some(FlowBreak::Page);
    check(&[prefix, heading, manual_break], &explicit_pages);
    assert_eq!(writer.to_bytes().unwrap(), input);
}

#[test]
fn legacy_vml_and_alternate_drawings_wrap_once() {
    use wpsio::float_layout::{AnchorOffset, EmuRect, WrapMode, WrapSide, wrap_line};

    let input = story_package(
        r#"<w:p xmlns:v="urn:schemas-microsoft-com:vml"
                 xmlns:o="urn:schemas-microsoft-com:office:office"
                 xmlns:w10="urn:schemas-microsoft-com:office:word"
                 xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"
                 xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing">
          <w:r><w:pict><v:shape id="_x0000_s1027" o:allowoverlap="f"
              style="position:absolute;width:20pt;height:10pt;mso-left-percent:200;mso-wrap-distance-left:2pt"
              coordsize="200,100" coordorigin="10,20" wrapcoords="10,20 210,20 210,120 10,120">
              <w10:wrap type="tight" side="left" anchorx="margin" anchory="text"/>
          </v:shape></w:pict></w:r>
          <w:r><mc:AlternateContent>
            <mc:Choice Requires="wp"><w:drawing><wp:inline/></w:drawing></mc:Choice>
            <mc:Fallback><w:pict><v:rect style="position:absolute;width:25pt;height:30pt"/></w:pict></mc:Fallback>
          </mc:AlternateContent></w:r>
          <w:r><w:pict><v:rect style="width:20pt;height:10pt"/></w:pict></w:r>
        </w:p>"#,
    );
    let writer = OoxmlWriter::from_bytes(&input).unwrap();
    let anchors = writer.read_floating_anchors(DOCUMENT).unwrap();
    assert_eq!(anchors.len(), 1);
    let anchor = &anchors[0];
    assert_eq!(anchor.id, Some(1027));
    assert_eq!(anchor.mode, WrapMode::Tight);
    assert_eq!(anchor.side, WrapSide::Left);
    assert!(!anchor.allow_overlap);
    assert_eq!(anchor.horizontal.as_ref().unwrap().relative_from, "margin");
    assert_eq!(
        anchor.horizontal.as_ref().unwrap().offset,
        AnchorOffset::Percent(20_000)
    );
    assert_eq!(
        anchor.polygon,
        [(0, 0), (21600, 0), (21600, 21600), (0, 21600)]
    );
    let frame = EmuRect {
        left: 0,
        top: 0,
        right: 1_000_000,
        bottom: 1_000_000,
    };
    let placed = anchor.place(frame, frame, true).unwrap();
    assert_eq!(placed.object.left, 200_000);
    let spans = wrap_line(0..1_000_000, 10..20, &[placed]);
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0], 0..174_600);
    assert_eq!(writer.to_bytes().unwrap(), input);
}

#[test]
fn floating_table_offsets_and_alignment_feed_the_line_exclusion() {
    use wpsio::float_layout::{AnchorOffset, EmuRect, wrap_line};
    use wpsio::page_layout::EMU_PER_TWIP as T;

    let input = story_package(
        r#"<w:tbl><w:tblPr><w:tblpPr w:vertAnchor="page" w:tblpXSpec="center" w:tblpY="101"
                w:leftFromText="20" w:rightFromText="30"/><w:tblOverlap w:val="never"/>
            </w:tblPr><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl>
            <w:tbl><w:tblPr><w:tblpPr/></w:tblPr><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl>"#,
    );
    let writer = OoxmlWriter::from_bytes(&input).unwrap();
    let positions = writer.read_floating_tables(DOCUMENT).unwrap();
    assert_eq!(positions.len(), 1);
    assert_eq!(
        positions[0].xml_range,
        writer.read_tables(DOCUMENT).unwrap()[0].xml_range
    );
    let position = &positions[0].position;
    assert_eq!(position.horizontal.relative_from, "column");
    assert_eq!(
        position.horizontal.offset,
        AnchorOffset::Align("center".into())
    );
    assert_eq!(position.vertical.relative_from, "page");
    assert_eq!(position.vertical.offset, AnchorOffset::Emu(100 * T));
    assert!(!position.allow_overlap);

    let frame = EmuRect {
        left: 0,
        top: 0,
        right: 1000 * T,
        bottom: 1000 * T,
    };
    let placed = position
        .place((200 * T, 100 * T), frame, frame, true)
        .unwrap();
    assert_eq!(
        wrap_line(0..1000 * T, 120 * T..140 * T, &[placed]),
        [0..380 * T, 630 * T..1000 * T]
    );
}

#[test]
fn vml_text_paths_keep_direct_values_and_skip_templates_and_spoofs() {
    let input = package(styles().into_bytes(), false);
    let mut writer = OoxmlWriter::from_bytes(&input).unwrap();
    let xml = format!(
        r##"<w:document xmlns:w="{W}" xmlns:v="urn:schemas-microsoft-com:vml" xmlns:x="urn:not-vml">
          <w:body><w:p><w:r><w:pict>
            <v:shapetype id="template"><v:textpath string="not a shape" on="t"/></v:shapetype>
            <v:group><v:shape x:id="spoof" id="real" type="#template">
              <v:textpath x:string="spoof" string="艺术字 &amp; Ω" x:on="t" on="f" fitshape="t" style="font-family:'明朝'"/>
              <x:textpath string="namespace spoof"/>
            </v:shape></v:group>
            <v:shape><v:textpath string=""/></v:shape>
            <v:shape><v:textpath x:string="namespaced attribute"/></v:shape>
          </w:pict><x:pict><v:shape><v:textpath string="spoof pict"/></v:shape></x:pict>
          </w:r></w:p></w:body>
        </w:document>"##
    );
    writer.replace_part(DOCUMENT, xml.into_bytes()).unwrap();
    let paths = writer.read_vml_text_paths(DOCUMENT).unwrap();
    assert_eq!(paths.len(), 2);
    assert_eq!(paths[0].text, "艺术字 & Ω");
    assert_eq!(paths[0].shape_id.as_deref(), Some("real"));
    assert_eq!(paths[0].shape_type.as_deref(), Some("#template"));
    assert_eq!(paths[0].on.as_deref(), Some("f"));
    assert_eq!(paths[0].fit_shape.as_deref(), Some("t"));
    assert_eq!(paths[0].style.as_deref(), Some("font-family:'明朝'"));
    assert_eq!(paths[1].text, "");
    assert_eq!(paths[1].on, None);
    assert!(writer.read_vml_text_paths("word/missing.xml").is_err());
}

#[test]
fn ooxml_emphasis_uses_inherited_marks_and_keeps_explicit_clear() {
    use wpsio::EmphasisMark::{Cleared, Dot, OtherOoxml};

    let style_xml = format!(
        r#"<w:styles xmlns:w="{W}"><w:docDefaults><w:rPrDefault><w:rPr><w:em w:val="dot"/></w:rPr></w:rPrDefault></w:docDefaults></w:styles>"#
    );
    let input = story_package("");
    let mut writer = OoxmlWriter::from_bytes(&input).unwrap();
    writer
        .insert_related_part(
            DOCUMENT,
            "custom/emphasis-styles.xml",
            style_xml.into_bytes(),
            STYLES_TYPE,
            "styles",
            &format!("{OFFICE_REL}/styles"),
        )
        .unwrap();
    let document = format!(
        r#"<w:document xmlns:w="{W}" xmlns:x="urn:extension"><w:body><w:p>
          <w:r><w:t>inherit</w:t></w:r>
          <w:r><w:rPr><w:em w:val="none"/><x:em x:val="foo"/></w:rPr><w:t>clear</w:t></w:r>
          <w:r><w:rPr><w:em w:val="vendorMark"/></w:rPr><w:t>unknown</w:t></w:r>
          <w:r><w:rPr><w:em x:val="none"/></w:rPr><w:t>invalid</w:t></w:r>
        </w:p></w:body></w:document>"#
    );
    writer.replace_part(DOCUMENT, document.into_bytes()).unwrap();
    let result = writer.resolve_formatting(DOCUMENT, DOCUMENT).unwrap();
    let runs = &result[0].runs;
    assert_eq!(runs[0].character_emphasis().unwrap(), Some(Dot));
    assert_eq!(runs[1].character_emphasis().unwrap(), Some(Cleared));
    assert_eq!(runs[2].character_emphasis().unwrap(), Some(OtherOoxml("vendorMark".into())));
    assert!(runs[3].character_emphasis().is_err());
}

#[test]
fn drawing_shape_strokes_keep_explicit_no_fill_and_zero_width() {
    use wpsio::DrawingLinePaint::{NoFill, Other, Srgb};

    let input = story_package("");
    let mut writer = OoxmlWriter::from_bytes(&input).unwrap();
    let xml = format!(
        r#"<w:document xmlns:w="{W}"
            xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"
            xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
            xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"
            xmlns:x="urn:other">
          <w:body><w:p><w:r><w:drawing><wp:inline>
            <wp:docPr id="17"/>
            <a:graphic><a:graphicData>
              <wps:wsp><wps:spPr><a:ln x:w="10" w="0"><a:noFill/></a:ln></wps:spPr></wps:wsp>
              <wps:wsp><wps:spPr><a:ln><a:solidFill><a:srgbClr val="13FAa0"><a:alpha val="0"/></a:srgbClr></a:solidFill></a:ln></wps:spPr></wps:wsp>
              <wps:wsp><wps:spPr><a:ln><a:solidFill><a:schemeClr val="accent1"/></a:solidFill></a:ln></wps:spPr></wps:wsp>
              <wps:wsp><wps:spPr><a:ln/></wps:spPr></wps:wsp>
              <wps:wsp><wps:spPr><x:ln x:w="10"/></wps:spPr></wps:wsp>
            </a:graphicData></a:graphic>
          </wp:inline></w:drawing></w:r></w:p></w:body>
        </w:document>"#
    );
    writer.replace_part(DOCUMENT, xml.as_bytes().to_vec()).unwrap();
    let strokes = writer.read_drawing_shape_outlines(DOCUMENT).unwrap();
    assert_eq!(strokes.len(), 4);
    assert_eq!(strokes[0].drawing_id, Some(17));
    assert_eq!(strokes[0].paint, Some(NoFill));
    assert_eq!(strokes[0].width_emu, Some(0));
    assert_eq!(strokes[1].paint, Some(Srgb([0x13, 0xfa, 0xa0])));
    assert_eq!(strokes[1].width_emu, None);
    assert_eq!(strokes[2].paint, Some(Other("schemeClr".into())));
    assert_eq!(strokes[3].paint, None);
    writer.replace_part(DOCUMENT, xml.replace("13FAa0", "bad").into_bytes()).unwrap();
    assert!(writer.read_drawing_shape_outlines(DOCUMENT).is_err());
}
