//! East Asian phonetic guides stored as binary Word EQ fields.

use std::ops::Range;

use crate::container::STREAM_WORD_DOCUMENT;
use crate::doc::resolve_units;
use crate::{WpsDocument, WpsError};

/// One EQ phonetic guide in a binary Writer story.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryRubyAnnotation {
    /// Global UTF-16 range, including the field's opening and closing marks.
    pub cp: Range<u32>,
    pub base: String,
    pub annotation: String,
    pub alignment: Option<String>,
    pub font: Option<String>,
    pub annotation_half_points: Option<u32>,
    /// The vertical raise in points as written by the EQ field's up switch.
    pub raise_points: i32,
}

impl WpsDocument {
    /// Recognize Word's EQ phonetic-guide form across the binary text stories.
    /// The original field instruction and optional cached result are preserved.
    /// # Errors
    /// Returns an error when the WordDocument piece table cannot be read.
    pub fn read_binary_ruby_annotations(&self) -> Result<Vec<BinaryRubyAnnotation>, WpsError> {
        let units = resolve_units(self.container.require(STREAM_WORD_DOCUMENT)?, &self.clx)?;
        let mut fields = Vec::new();
        let mut ruby = Vec::new();
        for (at, unit) in units.iter().copied().enumerate() {
            match unit {
                0x13 => fields.push((at, None)),
                0x14 => {
                    if let Some((_, end)) = fields.last_mut() {
                        end.get_or_insert(at);
                    }
                }
                0x15 => {
                    if let Some((start, end)) = fields.pop()
                        && let Ok(code) = String::from_utf16(&units[start + 1..end.unwrap_or(at)])
                        && let Some(annotation) = read_eq(&code, start as u32..(at + 1) as u32)
                    {
                        ruby.push(annotation);
                    }
                }
                _ => {}
            }
        }
        ruby.sort_unstable_by_key(|annotation| annotation.cp.start);
        Ok(ruby)
    }
}

fn read_eq(code: &str, cp: Range<u32>) -> Option<BinaryRubyAnnotation> {
    let code = code.trim();
    let keyword_end = code.find(|c: char| c.is_whitespace() || c == '\\')?;
    if !code[..keyword_end].eq_ignore_ascii_case("eq") {
        return None;
    }
    let mut rest = code[keyword_end..].trim_start();
    let mut font = None;
    let mut size = None;
    let mut alignment = Some("center");
    while let Some(switch) = rest.strip_prefix("\\*") {
        let switch = switch.trim_start();
        let (argument, tail) = if let Some(quoted) = switch.strip_prefix('"') {
            quoted.split_once('"')?
        } else {
            switch.split_at(
                switch
                    .find(|c: char| c.is_whitespace() || c == '\\')
                    .unwrap_or(switch.len()),
            )
        };
        rest = tail.trim_start();
        let name = argument.to_ascii_lowercase();
        if name.starts_with("font:") {
            font = Some(argument[5..].to_owned());
        } else if let Some(value) = name.strip_prefix("hps") {
            size = value.parse::<u32>().ok();
        } else if let Some(value) = name.strip_prefix("jc") {
            alignment = match value {
                "0" => Some("center"),
                "1" => Some("distributeLetter"),
                "2" => Some("distributeSpace"),
                "3" => Some("left"),
                "4" => Some("right"),
                _ => None,
            };
        }
    }
    if font.is_none() && size.is_none() {
        return None;
    }
    let (overlay, content) = rest.split_once('(')?;
    if !matches!(
        overlay.trim().to_ascii_lowercase().as_str(),
        "\\o" | "\\o\\ad" | "\\o\\ac" | "\\o\\al" | "\\o\\ar"
    ) {
        return None;
    }

    let content = content.trim().strip_suffix(')')?.trim();
    if !content.get(..5)?.eq_ignore_ascii_case("\\s\\up") {
        return None;
    }
    let (raise, remaining) = content[5..].split_once('(')?;
    let (annotation, remaining) = remaining.split_once(')')?;
    let base = remaining.trim_start().strip_prefix([',', ';'])?.trim();
    let is_text = |text: &str| {
        !text.is_empty() && !text.contains(['(', ')', '\\']) && !text.chars().any(char::is_control)
    };
    if !is_text(base) || !is_text(annotation) {
        return None;
    }
    Some(BinaryRubyAnnotation {
        cp,
        base: base.to_owned(),
        annotation: annotation.to_owned(),
        alignment: alignment.map(str::to_owned),
        font,
        annotation_half_points: size,
        raise_points: raise.trim().parse().ok()?,
    })
}
