//! Resolve WordprocessingML theme font selectors through the DrawingML theme.

use std::collections::BTreeMap;

use roxmltree::{Document, Node};

use crate::format::xml_text;
use crate::theme_parts::{invalid, scheme, settings_namespace};
use crate::word_xml::{child, related_part};
use crate::{OoxmlWriter, WordProperties, WpsError};

/// The font faces in one major or minor theme font collection.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThemeFontSet {
    pub latin: Option<String>,
    pub east_asia: Option<String>,
    pub complex_script: Option<String>,
    /// Supplemental faces keyed by ISO 15924 script code.
    pub supplemental: BTreeMap<String, String>,
}

/// Explicit document settings governing selection of supplemental theme fonts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThemeFontLanguages {
    pub latin: Option<String>,
    pub east_asia: Option<String>,
    pub complex_script: Option<String>,
}

/// The theme font scheme and its language settings, if stored.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThemeFonts {
    pub major: ThemeFontSet,
    pub minor: ThemeFontSet,
    pub languages: ThemeFontLanguages,
}

/// Font faces for the four WordprocessingML run font slots.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FontFamilies {
    pub ascii: Option<String>,
    pub high_ansi: Option<String>,
    pub east_asia: Option<String>,
    pub complex_script: Option<String>,
}

impl ThemeFonts {
    /// Map the run's composed rFonts properties to family names. An explicit
    /// theme selector takes precedence over the literal face in the same slot.
    /// An unresolved selector falls back to the literal face when available.
    ///
    /// Returns the requested families, independent of installed fonts and the
    /// renderer's per-character slot selection.
    #[must_use]
    pub fn resolve_run(&self, run: &WordProperties) -> FontFamilies {
        let Some(fonts) = run.get("rFonts") else {
            return FontFamilies::default();
        };
        let slot = |literal, theme| {
            fonts
                .attribute(theme)
                .and_then(|token| self.resolve_selector(token))
                .or_else(|| fonts.attribute(literal).filter(|face| !face.is_empty()))
                .map(str::to_owned)
        };
        FontFamilies {
            ascii: slot("ascii", "asciiTheme"),
            high_ansi: slot("hAnsi", "hAnsiTheme"),
            east_asia: slot("eastAsia", "eastAsiaTheme"),
            complex_script: slot("cs", "cstheme"),
        }
    }

    /// Resolve a single ST_Theme selector, such as `minorEastAsia`.
    #[must_use]
    pub fn resolve_selector(&self, token: &str) -> Option<&str> {
        let (set, suffix) = if let Some(suffix) = token.strip_prefix("major") {
            (&self.major, suffix)
        } else {
            (&self.minor, token.strip_prefix("minor")?)
        };
        let (language, face) = match suffix {
            "Ascii" | "HAnsi" => (&self.languages.latin, &set.latin),
            "EastAsia" => (&self.languages.east_asia, &set.east_asia),
            "Bidi" => (&self.languages.complex_script, &set.complex_script),
            _ => return None,
        };
        language
            .as_deref()
            .and_then(script)
            .and_then(|code| {
                set.supplemental
                    .iter()
                    .find_map(|(key, face)| key.eq_ignore_ascii_case(code).then_some(face.as_str()))
            })
            .or(face.as_deref())
    }
}

impl OoxmlWriter<'_> {
    /// Read theme font faces and theme language settings via the document part's
    /// relationships. The source is usually the main WordprocessingML document.
    ///
    /// # Errors
    ///
    /// Returns an error for ambiguous or invalid relationships, a missing
    /// related part, or malformed theme/settings XML.
    pub fn read_theme_fonts(&self, source: &str) -> Result<Option<ThemeFonts>, WpsError> {
        let links = self.relationships(Some(source))?;
        let Some(theme) = related_part(self, &links, "theme")? else {
            return Ok(None);
        };
        let bytes = self.read_part(theme)?;
        let xml = xml_text(&bytes)?;
        let document = Document::parse(&xml).map_err(|e| invalid(e.to_string()))?;
        let (scheme, ns) = scheme(document.root_element(), "fontScheme")?;
        let major = read_set(scheme, ns, "majorFont")?;
        let minor = read_set(scheme, ns, "minorFont")?;
        let languages = if let Some(settings) = related_part(self, &links, "settings")? {
            let raw = self.read_part(settings)?;
            read_languages(&xml_text(&raw)?)?
        } else {
            ThemeFontLanguages::default()
        };
        Ok(Some(ThemeFonts {
            major,
            minor,
            languages,
        }))
    }
}

fn read_set(parent: Node<'_, '_>, ns: &str, name: &str) -> Result<ThemeFontSet, WpsError> {
    let node =
        child(parent, ns, name).ok_or_else(|| invalid(format!("missing DrawingML {name}")))?;
    let face = |name| {
        child(node, ns, name)
            .and_then(|node| node.attribute("typeface"))
            .filter(|face| !face.is_empty())
            .map(str::to_owned)
    };
    let supplemental = node
        .children()
        .filter(|n| n.has_tag_name((ns, "font")))
        .filter_map(|n| Some((n.attribute("script")?, n.attribute("typeface")?)))
        .filter(|(script, face)| !script.is_empty() && !face.is_empty())
        .map(|(script, face)| (script.into(), face.into()))
        .collect();
    Ok(ThemeFontSet {
        latin: face("latin"),
        east_asia: face("ea"),
        complex_script: face("cs"),
        supplemental,
    })
}

fn read_languages(xml: &str) -> Result<ThemeFontLanguages, WpsError> {
    let doc = Document::parse(xml).map_err(|e| invalid(e.to_string()))?;
    let root = doc.root_element();
    let ns = settings_namespace(root)?;
    let value = |key| {
        child(root, ns, "themeFontLang")
            .and_then(|node| node.attribute((ns, key)))
            .map(str::to_owned)
    };
    Ok(ThemeFontLanguages {
        latin: value("val"),
        east_asia: value("eastAsia"),
        complex_script: value("bidi"),
    })
}

fn script(language: &str) -> Option<&str> {
    let mut tags = language.split('-');
    let base = tags.next()?;
    let rest: Vec<_> = tags.take_while(|tag| tag.len() > 1).collect();
    if let Some(code) = rest
        .iter()
        .copied()
        .find(|tag| tag.len() == 4 && tag.bytes().all(|b| b.is_ascii_alphabetic()))
    {
        return Some(code);
    }
    Some(match base.to_ascii_lowercase().as_str() {
        "zh" | "yue" => {
            if base.eq_ignore_ascii_case("yue")
                || rest.iter().any(|tag| {
                    ["TW", "MO", "HK"]
                        .iter()
                        .any(|region| tag.eq_ignore_ascii_case(region))
                })
            {
                "Hant"
            } else {
                "Hans"
            }
        }
        "ja" => "Jpan",
        "ko" => "Hang",
        "ar" | "fa" | "ur" => "Arab",
        "he" | "yi" => "Hebr",
        "syr" => "Syrc",
        "hi" | "mr" | "ne" | "sa" => "Deva",
        "bn" | "as" => "Beng",
        "pa" => {
            if rest.iter().any(|tag| tag.eq_ignore_ascii_case("PK")) {
                "Arab"
            } else {
                "Guru"
            }
        }
        "gu" => "Gujr",
        "or" => "Orya",
        "ta" => "Taml",
        "te" => "Telu",
        "kn" => "Knda",
        "ml" => "Mlym",
        "si" => "Sinh",
        "th" => "Thai",
        "lo" => "Laoo",
        "bo" => "Tibt",
        "my" => "Mymr",
        "km" => "Khmr",
        "ru" | "uk" | "bg" | "mk" | "be" | "sr" => "Cyrl",
        "el" => "Grek",
        "hy" => "Armn",
        "ka" => "Geor",
        "am" | "ti" => "Ethi",
        "dv" => "Thaa",
        "chr" => "Cher",
        "iu" => "Cans",
        "ug" => "Arab",
        "en" | "de" | "fr" | "es" | "it" | "pt" | "nl" | "vi" | "id" | "sv" | "da" | "no"
        | "fi" | "is" | "pl" | "cs" | "sk" | "hu" | "tr" | "ro" | "hr" | "sl" | "et" | "lv"
        | "lt" | "ms" | "sw" => "Latn",
        _ => return None,
    })
}
