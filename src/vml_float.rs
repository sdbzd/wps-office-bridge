//! VML floating-object geometry carried by WordprocessingML stories.

use std::collections::BTreeMap;

use roxmltree::Node;

use crate::float_layout::{
    AnchorOffset, AnchorPosition, FloatingAnchor, WrapInsets, WrapMode, WrapSide, paragraph_range,
};

const VML: &str = "urn:schemas-microsoft-com:vml";
const OFFICE: &str = "urn:schemas-microsoft-com:office:office";
const WORD_VML: &str = "urn:schemas-microsoft-com:office:word";

pub(crate) fn candidate(node: Node<'_, '_>) -> bool {
    node.tag_name().namespace() == Some(VML)
        && matches!(
            node.tag_name().name(),
            "shape"
                | "group"
                | "rect"
                | "roundrect"
                | "oval"
                | "line"
                | "arc"
                | "polyline"
                | "curve"
                | "image"
        )
}

pub(crate) fn read_anchor(node: Node<'_, '_>) -> Option<FloatingAnchor> {
    if !candidate(node) || node.ancestors().skip(1).any(candidate) {
        return None;
    }
    let styles: BTreeMap<_, _> = node
        .attribute("style")?
        .split(';')
        .filter_map(|item| item.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim()))
        .collect();
    let style = |key: &str| styles.get(key).copied();
    let wrap = node
        .children()
        .find(|child| child.has_tag_name((WORD_VML, "wrap")));
    let position = style("position");
    if position != Some("absolute") && !(position == Some("relative") && wrap.is_some()) {
        return None;
    }

    let width = distance(style("width")?)?;
    let height = distance(style("height")?)?;
    let axis = |horizontal| {
        let (relative, align, margin, alternate, percent, wrap_attr) = if horizontal {
            (
                "mso-position-horizontal-relative",
                "mso-position-horizontal",
                "margin-left",
                "left",
                "mso-left-percent",
                "anchorx",
            )
        } else {
            (
                "mso-position-vertical-relative",
                "mso-position-vertical",
                "margin-top",
                "top",
                "mso-top-percent",
                "anchory",
            )
        };
        let relative_to = style(relative)
            .or_else(|| wrap.and_then(|wrap| wrap.attribute(wrap_attr)))
            .unwrap_or("text");
        let relative_from = match (relative_to, horizontal) {
            ("text", true) => "column",
            ("text", false) => "paragraph",
            ("char", true) => "character",
            ("left-margin", true) => "leftMargin",
            ("right-margin", true) => "rightMargin",
            ("top-margin", false) => "topMargin",
            ("bottom-margin", false) => "bottomMargin",
            ("inner-margin-area", _) => "insideMargin",
            ("outer-margin-area", _) => "outsideMargin",
            (other, _) => other,
        };
        let alignment = style(align).filter(|value| {
            matches!(
                *value,
                "left" | "right" | "top" | "bottom" | "center" | "inside" | "outside"
            )
        });
        let percentage = style(percent)
            .and_then(|value| value.parse::<i64>().ok())
            .and_then(|value| value.checked_mul(100));
        let offset = if let Some(alignment) = alignment {
            AnchorOffset::Align(alignment.to_owned())
        } else if let Some(percentage) = percentage {
            AnchorOffset::Percent(percentage)
        } else {
            AnchorOffset::Emu(
                style(margin)
                    .or_else(|| style(alternate))
                    .and_then(distance)
                    .unwrap_or(0),
            )
        };
        AnchorPosition {
            relative_from: relative_from.to_owned(),
            offset,
        }
    };
    let mode = match wrap
        .and_then(|wrap| wrap.attribute("type"))
        .or_else(|| style("mso-wrap-style"))
    {
        Some("square") => WrapMode::Square,
        Some("tight") => WrapMode::Tight,
        Some("through") => WrapMode::Through,
        Some("topAndBottom" | "topandbottom") => WrapMode::TopBottom,
        _ => WrapMode::None,
    };
    let side = match wrap.and_then(|wrap| wrap.attribute("side")) {
        Some("left") => WrapSide::Left,
        Some("right") => WrapSide::Right,
        Some("largest") => WrapSide::Largest,
        _ => WrapSide::Both,
    };
    let spacing = |key| style(key).and_then(distance).unwrap_or(0);
    let distances = WrapInsets {
        left: spacing("mso-wrap-distance-left"),
        right: spacing("mso-wrap-distance-right"),
        top: spacing("mso-wrap-distance-top"),
        bottom: spacing("mso-wrap-distance-bottom"),
    };
    let name = node.attribute("id").map(str::to_owned);
    let id = node
        .attribute((OFFICE, "spid"))
        .or(node.attribute("id"))
        .and_then(|raw| raw.strip_prefix("_x0000_s").unwrap_or(raw).parse().ok());
    let z = style("z-index").and_then(|raw| raw.parse::<i64>().ok());
    Some(FloatingAnchor {
        xml_range: node.range(),
        paragraph_range: paragraph_range(node),
        id,
        name,
        extent: (width, height),
        horizontal: Some(axis(true)),
        vertical: Some(axis(false)),
        simple_position: None,
        mode,
        side,
        distances,
        effects: rotation_effects(style("rotation"), width, height),
        polygon: polygon(node).unwrap_or_default(),
        behind_text: z.is_some_and(|value| value < 0),
        allow_overlap: office_bool(node.attribute((OFFICE, "allowoverlap"))),
        layout_in_cell: office_bool(node.attribute((OFFICE, "allowincell"))),
        stacking_order: z.and_then(|value| u32::try_from(value).ok()),
    })
}

fn office_bool(value: Option<&str>) -> bool {
    !matches!(value, Some("0" | "false" | "f" | "off"))
}

fn rotation_effects(rotation: Option<&str>, width: i64, height: i64) -> WrapInsets {
    let degrees = rotation
        .and_then(|raw| {
            if let Some(fixed) = raw.strip_suffix("fd") {
                fixed.parse::<f64>().ok().map(|degrees| degrees / 65_536.0)
            } else {
                raw.parse::<f64>().ok()
            }
        })
        .filter(|degrees| degrees.is_finite())
        .unwrap_or(0.0);
    let (sin, cos) = degrees.rem_euclid(360.0).to_radians().sin_cos();
    let w = width as f64;
    let h = height as f64;
    let x = (cos.abs() * w + sin.abs() * h - w) * 0.5;
    let y = (sin.abs() * w + cos.abs() * h - h) * 0.5;
    WrapInsets {
        left: x.round() as i64,
        right: x.round() as i64,
        top: y.round() as i64,
        bottom: y.round() as i64,
    }
}

fn numbers(raw: &str) -> Option<Vec<i64>> {
    raw.split(|ch: char| ch == ',' || ch.is_ascii_whitespace())
        .filter(|value| !value.is_empty())
        .map(|value| value.parse().ok())
        .collect()
}

fn polygon(node: Node<'_, '_>) -> Option<Vec<(i64, i64)>> {
    let points = numbers(node.attribute("wrapcoords")?)?;
    let size = node
        .attribute("coordsize")
        .map(numbers)
        .unwrap_or_else(|| Some(vec![21_600, 21_600]))?;
    let origin = node
        .attribute("coordorigin")
        .map(numbers)
        .unwrap_or_else(|| Some(vec![0, 0]))?;
    let [width, height] = size.as_slice() else {
        return None;
    };
    let [x0, y0] = origin.as_slice() else {
        return None;
    };
    if *width <= 0 || *height <= 0 || points.len() % 2 != 0 {
        return None;
    }
    let scaled = |value: i64, origin: i64, scale: i64| {
        i64::try_from((i128::from(value) - i128::from(origin)) * 21_600 / i128::from(scale)).ok()
    };
    points
        .as_chunks::<2>()
        .0
        .iter()
        .map(|[x, y]| Some((scaled(*x, *x0, *width)?, scaled(*y, *y0, *height)?)))
        .collect()
}

fn distance(raw: &str) -> Option<i64> {
    if raw == "0" {
        return Some(0);
    }
    for (unit, scale) in [
        ("pt", 12_700.0),
        ("in", 914_400.0),
        ("cm", 360_000.0),
        ("mm", 36_000.0),
        ("pc", 152_400.0),
        ("px", 9_525.0),
        ("emu", 1.0),
    ] {
        if let Some(number) = raw.strip_suffix(unit) {
            let value = number.trim().parse::<f64>().ok()? * scale;
            return value.is_finite().then_some(value.round() as i64);
        }
    }
    None
}
