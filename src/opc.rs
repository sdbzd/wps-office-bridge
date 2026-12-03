//! Relationships and content types for Office Open XML packages.

use roxmltree::{Document, Node};

use crate::format::xml_text;
use crate::ooxml::{OoxmlWriter, encode_xml};
use crate::{WpsError, WpsFormatError};

const TYPES: &str = "[Content_Types].xml";
const TYPES_NS: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const RELS_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const RELS_TYPE: &str = "application/vnd.openxmlformats-package.relationships+xml";

/// Target of an Open Packaging Conventions relationship.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelationshipTarget {
    /// A package path, resolved from the source part, with an optional fragment.
    Internal {
        part: String,
        fragment: Option<String>,
    },
    /// An external URI, left as declared.
    External(String),
}

/// A relationship from the package root or a specific part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relationship {
    /// Source-local relationship ID.
    pub id: String,
    /// Relationship type URI.
    pub relationship_type: String,
    /// Resolved or external target.
    pub target: RelationshipTarget,
}

impl OoxmlWriter<'_> {
    /// Read relationships of an existing part, or of the package root for
    /// `None`. An absent relationship part yields an empty list.
    ///
    /// # Errors
    ///
    /// Returns an error for a missing source, duplicate IDs, malformed XML,
    /// or an invalid internal target path.
    pub fn relationships(&self, source: Option<&str>) -> Result<Vec<Relationship>, WpsError> {
        if let Some(source) = source {
            self.require_part(source)?;
        }
        let path = relationship_part(source);
        match self.resolve_part_name(&path)? {
            Some(name) => self.read_relationships(source, name),
            None => Ok(Vec::new()),
        }
    }

    /// Look up the assigned content type of a current package part.
    ///
    /// # Errors
    ///
    /// Returns an error for a missing part, invalid metadata, or a duplicate
    /// matching declaration. Returns `None` when the manifest has no match.
    pub fn content_type(&self, part: &str) -> Result<Option<String>, WpsError> {
        if part == TYPES || !self.exists(part) {
            return Err(WpsFormatError::MissingStream(part.into()).into());
        }
        let manifest = self.read_part(TYPES)?;
        let xml = xml_text(&manifest)?;
        let doc = Document::parse(&xml).map_err(invalid_xml)?;
        let root = doc.root_element();
        if !root.has_tag_name((TYPES_NS, "Types")) {
            return Err(invalid_metadata("unexpected OPC metadata root"));
        }
        if let Some(node) = part_override(root, &format!("/{part}"))? {
            return Ok(Some(required(node, "ContentType")?.to_owned()));
        }
        let file = part.rsplit('/').next().unwrap_or_default();
        let Some((_, extension)) = file.rsplit_once('.') else {
            return Ok(None);
        };
        default_declaration(root, extension)?
            .map(|node| required(node, "ContentType").map(str::to_owned))
            .transpose()
    }

    /// Create an internal target part and update its source relationships and
    /// the package content-type manifest in one operation.
    ///
    /// Package paths omit the leading slash. This API accepts normalized ASCII
    /// OPC paths, including URI-escaped segments. The caller supplies a
    /// payload matching the content type and updates any IDs used in the
    /// source XML. Existing relationships and manifest elements are retained.
    ///
    /// # Errors
    ///
    /// Returns an error if the source is missing, the path or metadata is
    /// invalid, an ID or part already exists, or the package is signed.
    pub fn insert_related_part(
        &mut self,
        source: &str,
        part: &str,
        payload: Vec<u8>,
        content_type: &str,
        id: &str,
        relationship_type: &str,
    ) -> Result<(), WpsError> {
        self.require_unsigned()?;
        self.require_part(source)?;
        validate_regular_part(part)?;
        if self
            .part_names()
            .any(|name| name.eq_ignore_ascii_case(part))
        {
            return Err(write_error("part already exists"));
        }
        if !valid_id(id) || !valid_media_type(content_type) || !absolute_uri(relationship_type) {
            return Err(write_error("invalid relationship ID, type or content type"));
        }
        let planned_rels = relationship_part(Some(source));
        let rels_name = self
            .resolve_part_name(&planned_rels)?
            .unwrap_or(&planned_rels)
            .to_owned();
        if self
            .read_relationships(Some(source), &rels_name)?
            .iter()
            .any(|rel| rel.id == id)
        {
            return Err(write_error("relationship ID already exists"));
        }
        let target = relative_target(source, part);
        let relationship = [
            ("Id", id),
            ("Type", relationship_type),
            ("Target", target.as_str()),
        ];
        let rels = if self.exists(&rels_name) {
            let bytes = self.read_part(&rels_name)?;
            edit_metadata(&bytes, (RELS_NS, "Relationships"), |xml, root| {
                append_element(xml, root, "Relationship", &relationship)
            })?
        } else {
            let mut xml = format!("<Relationships xmlns=\"{RELS_NS}\">");
            xml.push_str(&element("Relationship", &relationship));
            xml.push_str("</Relationships>");
            xml.into_bytes()
        };

        let part_name = format!("/{part}");
        let manifest = self.read_part(TYPES)?;
        let manifest = edit_metadata(&manifest, (TYPES_NS, "Types"), |xml, root| {
            if part_override(root, &part_name)?.is_some() {
                return Err(write_error("content-type override already exists"));
            }
            if self.exists(&rels_name) || relationship_default(root)? {
                return append_element(
                    xml,
                    root,
                    "Override",
                    &[("PartName", &part_name), ("ContentType", content_type)],
                );
            }
            let mut elements = append_element(
                xml,
                root,
                "Default",
                &[("Extension", "rels"), ("ContentType", RELS_TYPE)],
            )?;
            let doc = Document::parse(&elements).map_err(invalid_xml)?;
            elements = append_element(
                &elements,
                doc.root_element(),
                "Override",
                &[("PartName", &part_name), ("ContentType", content_type)],
            )?;
            Ok(elements)
        })?;

        self.transaction(|writer| {
            writer.stage_part(part, payload)?;
            writer.stage_part(TYPES, manifest)?;
            writer.stage_part(&rels_name, rels)
        })
    }

    /// Remove an internal relationship and its target part when it is a leaf
    /// with no other references from the package. Also remove its content-type
    /// override, if present. The caller updates any relationship IDs used
    /// directly in the source XML.
    ///
    /// # Errors
    ///
    /// Returns an error for a missing or external relationship, a target with
    /// outgoing relationships, an incoming relationship from another part or
    /// the package root, a malformed directory, or a signed package.
    pub fn remove_related_part(&mut self, source: &str, id: &str) -> Result<(), WpsError> {
        self.require_unsigned()?;
        self.require_part(source)?;
        let path = relationship_part(Some(source));
        let rels_name = self
            .resolve_part_name(&path)?
            .ok_or_else(|| write_error("source has no relationships"))?
            .to_owned();
        let rels = self.read_part(&rels_name)?;
        let relationships = parse_relationships(&rels, Some(source))?;
        let relationship = relationships
            .iter()
            .find(|rel| rel.id == id)
            .ok_or_else(|| write_error("relationship ID does not exist"))?;
        let RelationshipTarget::Internal {
            part,
            fragment: None,
        } = &relationship.target
        else {
            return Err(write_error(
                "expected an internal part target without a fragment",
            ));
        };
        let part = self
            .resolve_part_name(part)?
            .ok_or_else(|| WpsFormatError::MissingStream(part.clone()))?
            .to_owned();
        self.require_part(&part)?;
        let outgoing = relationship_part(Some(&part));
        if part.eq_ignore_ascii_case(source)
            || self
                .part_names()
                .any(|name| name.eq_ignore_ascii_case(&outgoing))
        {
            return Err(write_error(
                "the target is the source or has its own relationship part",
            ));
        }
        if part.eq_ignore_ascii_case("word/document.xml")
            || self.content_type(&part)?.as_deref().is_some_and(|mime| {
                crate::format::ooxml_kind(mime).is_some_and(|(app, _)| app == crate::App::Writer)
            })
        {
            return Err(write_error("cannot remove the main document part"));
        }

        for name in self.part_names() {
            let Some(relationship_source) = relationship_owner(name) else {
                continue;
            };
            for rel in self.read_relationships(relationship_source.as_deref(), name)? {
                if name == rels_name && rel.id == id {
                    continue;
                }
                if matches!(rel.target, RelationshipTarget::Internal { part: target, .. }
                    if target.eq_ignore_ascii_case(&part))
                {
                    return Err(write_error("the target has another incoming relationship"));
                }
            }
        }
        let manifest = self.read_part(TYPES)?;
        let part_name = format!("/{part}");
        let manifest = edit_metadata(&manifest, (TYPES_NS, "Types"), |xml, root| {
            let Some(node) = part_override(root, &part_name)? else {
                return Ok(xml.to_owned());
            };
            Ok(remove_element(xml, node))
        })?;
        let updated_rels = edit_metadata(&rels, (RELS_NS, "Relationships"), |xml, root| {
            let node = root
                .children()
                .find(|node| {
                    node.has_tag_name((RELS_NS, "Relationship")) && node.attribute("Id") == Some(id)
                })
                .ok_or_else(|| invalid_metadata("missing relationship element"))?;
            Ok(remove_element(xml, node))
        })?;

        self.transaction(|writer| {
            writer.stage_part(TYPES, manifest)?;
            if relationships.len() == 1 && !writer.has_original(&rels_name) {
                writer.stage_removal(&rels_name);
            } else {
                writer.stage_part(&rels_name, updated_rels)?;
            }
            writer.stage_removal(&part);
            Ok(())
        })
    }

    pub(crate) fn resolve_part_name(&self, path: &str) -> Result<Option<&str>, WpsError> {
        let mut matches = self
            .part_names()
            .filter(|name| name.eq_ignore_ascii_case(path));
        let name = matches.next();
        if matches.next().is_some() {
            return Err(invalid_metadata("ambiguous case-insensitive part name"));
        }
        Ok(name)
    }

    fn require_part(&self, part: &str) -> Result<(), WpsError> {
        validate_regular_part(part)?;
        if !self.exists(part) {
            return Err(WpsFormatError::MissingStream(part.into()).into());
        }
        Ok(())
    }

    pub(crate) fn transaction(
        &mut self,
        operation: impl FnOnce(&mut Self) -> Result<(), WpsError>,
    ) -> Result<(), WpsError> {
        let previous = self.changes.clone();
        if let Err(error) = operation(self) {
            self.changes = previous;
            return Err(error);
        }
        Ok(())
    }

    fn read_relationships(
        &self,
        source: Option<&str>,
        name: &str,
    ) -> Result<Vec<Relationship>, WpsError> {
        if !self.exists(name) {
            return Ok(Vec::new());
        }
        parse_relationships(&self.read_part(name)?, source)
    }
}

fn parse_relationships(bytes: &[u8], source: Option<&str>) -> Result<Vec<Relationship>, WpsError> {
    let xml = xml_text(bytes)?;
    let doc = Document::parse(&xml).map_err(invalid_xml)?;
    let root = doc.root_element();
    if !root.has_tag_name((RELS_NS, "Relationships")) {
        return Err(invalid_metadata("invalid relationship root"));
    }
    let mut ids = std::collections::HashSet::new();
    root.children()
        .filter(|node| node.has_tag_name((RELS_NS, "Relationship")))
        .map(|node| {
            let id = required(node, "Id")?;
            if !ids.insert(id) {
                return Err(invalid_metadata("duplicate relationship ID"));
            }
            let relationship_type = required(node, "Type")?.to_owned();
            let target = required(node, "Target")?;
            let target = match node.attribute("TargetMode") {
                Some("External") => RelationshipTarget::External(target.to_owned()),
                None | Some("Internal") => resolve_target(source, target)?,
                Some(_) => return Err(invalid_metadata("unknown relationship TargetMode")),
            };
            Ok(Relationship {
                id: id.to_owned(),
                relationship_type,
                target,
            })
        })
        .collect()
}

fn resolve_target(source: Option<&str>, target: &str) -> Result<RelationshipTarget, WpsError> {
    let (path, fragment) = target
        .split_once('#')
        .map_or((target, None), |(path, fragment)| {
            (path, Some(fragment.to_owned()))
        });
    if path.is_empty() {
        return source
            .map(|part| RelationshipTarget::Internal {
                part: part.into(),
                fragment,
            })
            .ok_or_else(|| invalid_metadata("empty internal target"));
    }
    let dir = source
        .and_then(|part| part.rsplit_once('/'))
        .map_or("", |(dir, _)| dir);
    let (path, mut segments) = if let Some(path) = path.strip_prefix('/') {
        (path, Vec::new())
    } else {
        (
            path,
            dir.split('/')
                .filter(|segment| !segment.is_empty())
                .collect(),
        )
    };
    for segment in path.split('/') {
        match segment {
            "." => {}
            ".." if segments.pop().is_some() => {}
            valid if valid_segment(valid) => segments.push(valid),
            _ => return Err(invalid_metadata("invalid internal OPC target")),
        }
    }
    let part = segments.join("/");
    if !valid_part_name(&part) {
        return Err(invalid_metadata("invalid resolved OPC target"));
    }
    Ok(RelationshipTarget::Internal { part, fragment })
}

fn relative_target(source: &str, target: &str) -> String {
    let dirs: Vec<_> = source
        .rsplit_once('/')
        .map(|(dir, _)| dir.split('/').collect())
        .unwrap_or_default();
    let target: Vec<_> = target.split('/').collect();
    let common = dirs
        .iter()
        .zip(&target)
        .take(target.len() - 1)
        .take_while(|(left, right)| left == right)
        .count();
    format!(
        "{}{}",
        "../".repeat(dirs.len() - common),
        target[common..].join("/")
    )
}

fn relationship_part(source: Option<&str>) -> String {
    match source {
        None => "_rels/.rels".into(),
        Some(part) => match part.rsplit_once('/') {
            Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
            None => format!("_rels/{part}.rels"),
        },
    }
}

fn relationship_owner(name: &str) -> Option<Option<String>> {
    let (dir, file) = name.rsplit_once('/')?;
    let (stem, suffix) = file.rsplit_once('.')?;
    if !suffix.eq_ignore_ascii_case("rels") {
        return None;
    }
    if dir.eq_ignore_ascii_case("_rels") {
        return Some((!stem.is_empty()).then(|| stem.to_owned()));
    }
    let (base, reserved) = dir.rsplit_once('/')?;
    reserved
        .eq_ignore_ascii_case("_rels")
        .then(|| Some(format!("{base}/{stem}")))
}

fn validate_regular_part(name: &str) -> Result<(), WpsError> {
    if !valid_part_name(name) || relationship_owner(name).is_some() {
        return Err(write_error("invalid or reserved OPC part path"));
    }
    Ok(())
}

fn valid_part_name(name: &str) -> bool {
    name.len() <= u16::MAX as usize && name.split('/').all(valid_segment)
}

fn valid_segment(segment: &str) -> bool {
    if segment.is_empty() || segment.ends_with('.') {
        return false;
    }
    let mut bytes = segment.as_bytes().iter().copied();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let Some(high) = bytes.next().and_then(|b| (b as char).to_digit(16)) else {
                return false;
            };
            let Some(low) = bytes.next().and_then(|b| (b as char).to_digit(16)) else {
                return false;
            };
            let value = (high * 16 + low) as u8;
            if unreserved(value) || matches!(value, b'/' | b'\\' | 0..=31 | 127) {
                return false;
            }
        } else if !unreserved(byte) && !b"!$&'()+,;=@".contains(&byte) {
            return false;
        }
    }
    true
}

fn unreserved(value: u8) -> bool {
    value.is_ascii_alphanumeric() || b"-._~".contains(&value)
}

fn valid_id(id: &str) -> bool {
    let mut bytes = id.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
}

fn valid_media_type(value: &str) -> bool {
    let token = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"!#$&^_.+-".contains(&b))
    };
    value
        .split_once('/')
        .is_some_and(|(name, subtype)| token(name) && token(subtype))
}

fn absolute_uri(value: &str) -> bool {
    value.split_once(':').is_some_and(|(scheme, path)| {
        scheme
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphabetic)
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b))
            && !path.is_empty()
            && path.bytes().all(|b| b.is_ascii_graphic())
    })
}

fn part_override<'a, 'input>(
    root: Node<'a, 'input>,
    path: &str,
) -> Result<Option<Node<'a, 'input>>, WpsError> {
    declaration(root, "Override", "PartName", path)
}

fn default_declaration<'a, 'input>(
    root: Node<'a, 'input>,
    extension: &str,
) -> Result<Option<Node<'a, 'input>>, WpsError> {
    declaration(root, "Default", "Extension", extension)
}

fn declaration<'a, 'input>(
    root: Node<'a, 'input>,
    tag: &str,
    attribute: &str,
    value: &str,
) -> Result<Option<Node<'a, 'input>>, WpsError> {
    let mut matches = root.children().filter(|node| {
        node.has_tag_name((TYPES_NS, tag))
            && node
                .attribute(attribute)
                .is_some_and(|entry| entry.eq_ignore_ascii_case(value))
    });
    let first = matches.next();
    if matches.next().is_some() {
        return Err(invalid_metadata("duplicate content-type declaration"));
    }
    Ok(first)
}

fn relationship_default(root: Node<'_, '_>) -> Result<bool, WpsError> {
    let Some(node) = default_declaration(root, "rels")? else {
        return Ok(false);
    };
    if node.attribute("ContentType") != Some(RELS_TYPE) {
        return Err(invalid_metadata("conflicting relationships content type"));
    }
    Ok(true)
}

fn edit_metadata(
    bytes: &[u8],
    tag: (&str, &str),
    edit: impl FnOnce(&str, Node<'_, '_>) -> Result<String, WpsError>,
) -> Result<Vec<u8>, WpsError> {
    let xml = xml_text(bytes)?;
    let doc = Document::parse(&xml).map_err(invalid_xml)?;
    let root = doc.root_element();
    if !root.has_tag_name(tag) {
        return Err(invalid_metadata("unexpected OPC metadata root"));
    }
    Ok(encode_xml(bytes, edit(&xml, root)?))
}

fn append_element(
    xml: &str,
    root: Node<'_, '_>,
    name: &str,
    attributes: &[(&str, &str)],
) -> Result<String, WpsError> {
    let range = root.range();
    let raw = &xml[range.clone()];
    let token_end = raw[1..]
        .find(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/')
        .ok_or_else(|| invalid_metadata("malformed OPC metadata root"))?
        + 1;
    let token = &raw[1..token_end];
    let qualified = token
        .split_once(':')
        .map_or_else(|| name.to_owned(), |(prefix, _)| format!("{prefix}:{name}"));
    let child = element(&qualified, attributes);
    let mut updated = xml.to_owned();
    if raw.ends_with("/>") {
        updated.replace_range(range.end - 2..range.end, &format!(">{child}</{token}>"));
    } else {
        let at = raw
            .rfind("</")
            .ok_or_else(|| invalid_metadata("missing metadata close tag"))?;
        updated.insert_str(range.start + at, &child);
    }
    Ok(updated)
}

fn element(name: &str, attributes: &[(&str, &str)]) -> String {
    let mut output = format!("<{name}");
    for &(key, value) in attributes {
        output.push_str(&format!(" {key}=\""));
        for ch in value.chars() {
            match ch {
                '&' => output.push_str("&amp;"),
                '"' => output.push_str("&quot;"),
                '<' => output.push_str("&lt;"),
                _ => output.push(ch),
            }
        }
        output.push('"');
    }
    output.push_str("/>");
    output
}

fn remove_element(xml: &str, node: Node<'_, '_>) -> String {
    let mut updated = xml.to_owned();
    updated.replace_range(node.range(), "");
    updated
}

fn required<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Result<&'a str, WpsError> {
    node.attribute(name)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| invalid_metadata("missing OPC relationship attribute"))
}

fn invalid_xml(error: roxmltree::Error) -> WpsError {
    invalid_metadata(&error.to_string())
}

fn invalid_metadata(message: &str) -> WpsError {
    WpsFormatError::Inconsistent(message.into()).into()
}

fn write_error(message: &str) -> WpsError {
    WpsError::Write(message.into())
}
