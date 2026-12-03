//! Theme colors for WordprocessingML text, borders and shading.

use std::collections::BTreeMap;

use roxmltree::{Document, Node};

use crate::format::xml_text;
use crate::theme_parts::{invalid, scheme, settings_namespace};
use crate::word_xml::{child, related_part};
use crate::{OoxmlWriter, WordProperties, WordProperty, WpsError};

const SCHEME: [&str; 12] = [
    "dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
    "hlink", "folHlink",
];

const MAPPING: [(&str, &str, &str, usize); 12] = [
    ("text1", "t1", "tx1", 0),
    ("background1", "bg1", "bg1", 1),
    ("text2", "t2", "tx2", 2),
    ("background2", "bg2", "bg2", 3),
    ("accent1", "accent1", "accent1", 4),
    ("accent2", "accent2", "accent2", 5),
    ("accent3", "accent3", "accent3", 6),
    ("accent4", "accent4", "accent4", 7),
    ("accent5", "accent5", "accent5", 8),
    ("accent6", "accent6", "accent6", 9),
    ("hyperlink", "hyperlink", "hlink", 10),
    ("followedHyperlink", "followedHyperlink", "folHlink", 11),
];

/// A color selected by a composed WordprocessingML property.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WordColor {
    /// The renderer selects the color based on the element and background.
    Automatic,
    /// sRGB channels in red, green, blue order.
    Rgb([u8; 3]),
}

/// Stored DrawingML palette and document-specific WordprocessingML mappings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThemeColors {
    palette: BTreeMap<&'static str, [u8; 3]>,
    mapping: BTreeMap<&'static str, usize>,
}

impl ThemeColors {
    /// Resolve a WordprocessingML theme token such as `text1` or `accent2`.
    /// Raw DrawingML palette names such as `dk1` can also be queried directly.
    #[must_use]
    pub fn resolve_selector(&self, token: &str) -> Option<[u8; 3]> {
        let slot = MAPPING
            .iter()
            .find(|&&(word, _, drawing, _)| token == word || token == drawing)
            .map(|&(word, _, _, default)| self.mapping.get(word).copied().unwrap_or(default))
            .or_else(|| palette_index(token))?;
        self.palette.get(SCHEME[slot]).copied()
    }

    /// Resolve an effective run's text color.
    #[must_use]
    pub fn resolve_run(&self, run: &WordProperties) -> Option<WordColor> {
        self.resolve_foreground(run.get("color")?)
    }

    /// Resolve color from a text color, underline, border or shading property.
    /// The property can carry a theme reference, a cached literal or `auto`.
    #[must_use]
    pub fn resolve_foreground(&self, property: &WordProperty) -> Option<WordColor> {
        let literal = if property.name == "color" {
            "val"
        } else {
            "color"
        };
        self.resolve(property, [literal, "themeColor", "themeTint", "themeShade"])
    }

    /// Resolve the background color of a shading property.
    #[must_use]
    pub fn resolve_shading_fill(&self, shading: &WordProperty) -> Option<WordColor> {
        self.resolve(
            shading,
            ["fill", "themeFill", "themeFillTint", "themeFillShade"],
        )
    }

    fn resolve(&self, property: &WordProperty, keys: [&str; 4]) -> Option<WordColor> {
        let [literal, theme, tint, shade] = keys;
        if let Some(base) = property
            .attribute(theme)
            .and_then(|token| self.resolve_selector(token))
        {
            let unit = |name| {
                property
                    .attribute(name)
                    .and_then(hex_byte)
                    .map(|value| f64::from(value) / 255.0)
            };
            let rgb = if let Some(tint) = unit(tint) {
                adjust_lightness(base, |lightness| 1.0 - (1.0 - lightness) * tint)
            } else if let Some(shade) = unit(shade) {
                adjust_lightness(base, |lightness| lightness * shade)
            } else {
                base
            };
            return Some(WordColor::Rgb(rgb));
        }
        match property.attribute(literal)? {
            "auto" => Some(WordColor::Automatic),
            rgb => parse_rgb(rgb).map(WordColor::Rgb),
        }
    }
}

impl OoxmlWriter<'_> {
    /// Read the main document's DrawingML palette and its color scheme mapping.
    /// With no theme relationship this returns `None`. A default
    /// `ThemeColors` still resolves literal colors.
    ///
    /// # Errors
    /// Returns an error for invalid relationships, missing targets, malformed
    /// theme/settings XML, or duplicated theme slots.
    pub fn read_theme_colors(&self, source: &str) -> Result<Option<ThemeColors>, WpsError> {
        let links = self.relationships(Some(source))?;
        let Some(part) = related_part(self, &links, "theme")? else {
            return Ok(None);
        };
        let raw = self.read_part(part)?;
        let xml = xml_text(&raw)?;
        let document = Document::parse(&xml).map_err(|e| invalid(e.to_string()))?;
        let (scheme, ns) = scheme(document.root_element(), "clrScheme")?;
        let mut colors = ThemeColors::default();
        for key in SCHEME {
            let mut slots = scheme
                .children()
                .filter(|node| node.has_tag_name((ns, key)));
            if let Some(slot) = slots.next() {
                if slots.next().is_some() {
                    return Err(invalid(format!("duplicated theme color {key}")));
                }
                if let Some(rgb) = slot
                    .children()
                    .find(Node::is_element)
                    .and_then(|n| drawing_color(n, ns))
                {
                    colors.palette.insert(key, rgb);
                }
            }
        }
        if let Some(part) = related_part(self, &links, "settings")? {
            let raw = self.read_part(part)?;
            let xml = xml_text(&raw)?;
            let doc = Document::parse(&xml).map_err(|e| invalid(e.to_string()))?;
            let root = doc.root_element();
            let ns = settings_namespace(root)?;
            if let Some(mapping) = child(root, ns, "clrSchemeMapping") {
                for (word, attribute, _, _) in MAPPING {
                    if let Some(target) = mapping.attribute((ns, attribute)).and_then(palette_index)
                    {
                        colors.mapping.insert(word, target);
                    }
                }
            }
        }
        Ok(Some(colors))
    }
}

fn palette_index(token: &str) -> Option<usize> {
    let name = match token {
        "dark1" => "dk1",
        "dark2" => "dk2",
        "light1" => "lt1",
        "light2" => "lt2",
        "hyperlink" => "hlink",
        "followedHyperlink" => "folHlink",
        other => other,
    };
    SCHEME.iter().position(|&value| value == name)
}

// Word uses the persisted sRGB equivalent for system colors. Theme slots can
// also store direct HSL or linear scRGB. Other DrawingML models and transforms
// remain available in the package and use any cached literal when read here.
fn drawing_color(node: Node<'_, '_>, ns: &str) -> Option<[u8; 3]> {
    if node.tag_name().namespace() != Some(ns) || node.children().any(|child| child.is_element()) {
        return None;
    }
    let percentage = |key| {
        let value = node.attribute(key)?;
        if let Some(number) = value.strip_suffix('%') {
            number
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .map(|v| v / 100.0)
        } else {
            value.parse::<i32>().ok().map(|v| f64::from(v) / 100_000.0)
        }
    };
    match node.tag_name().name() {
        "srgbClr" => parse_rgb(node.attribute("val")?),
        "sysClr" => parse_rgb(node.attribute("lastClr")?),
        "scrgbClr" => {
            let gamma = |linear: f64| {
                let unit = linear.clamp(0.0, 1.0);
                byte(if unit <= 0.003_130_8 {
                    unit * 12.92
                } else {
                    1.055 * unit.powf(1.0 / 2.4) - 0.055
                })
            };
            Some([
                gamma(percentage("r")?),
                gamma(percentage("g")?),
                gamma(percentage("b")?),
            ])
        }
        "hslClr" => {
            let hue = f64::from(node.attribute("hue")?.parse::<i32>().ok()?) / 1_800_000.0;
            let saturation = percentage("sat")?.clamp(0.0, 1.0);
            let lightness = percentage("lum")?.clamp(0.0, 1.0);
            let amplitude = saturation * lightness.min(1.0 - lightness);
            Some([0.0, 8.0, 4.0].map(|offset| {
                let wave = (hue + offset).rem_euclid(12.0);
                byte(lightness - amplitude * (wave - 3.0).min(9.0 - wave).clamp(-1.0, 1.0))
            }))
        }
        _ => None,
    }
}

fn parse_rgb(value: &str) -> Option<[u8; 3]> {
    if value.len() != 6 || !value.is_ascii() {
        return None;
    }
    Some([
        hex_byte(&value[..2])?,
        hex_byte(&value[2..4])?,
        hex_byte(&value[4..])?,
    ])
}

fn hex_byte(value: &str) -> Option<u8> {
    if value.len() == 2 && value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        u8::from_str_radix(value, 16).ok()
    } else {
        None
    }
}

// Changing HSL lightness while holding hue and saturation fixed moves the
// midpoint and rescales all channels proportionally around that midpoint.
fn adjust_lightness(rgb: [u8; 3], adjust: impl FnOnce(f64) -> f64) -> [u8; 3] {
    let [r, g, b] = rgb.map(|channel| f64::from(channel) / 255.0);
    let lightness = (r.max(g).max(b) + r.min(g).min(b)) / 2.0;
    let adjusted = adjust(lightness);
    let amplitude = lightness.min(1.0 - lightness);
    if amplitude == 0.0 {
        return [byte(adjusted); 3];
    }
    let scale = adjusted.min(1.0 - adjusted) / amplitude;
    [r, g, b].map(|channel| byte(adjusted + (channel - lightness) * scale))
}

fn byte(unit: f64) -> u8 {
    (unit.clamp(0.0, 1.0) * 255.0).round() as u8
}
