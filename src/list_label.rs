//! Number symbols shared by Writer list label readers.

/// Layout behavior immediately following a numbered list label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListSuffix {
    Tab,
    Space,
    Nothing,
}

pub(crate) fn format_number(format: &str, value: i64) -> Option<String> {
    match format {
        "decimal" | "decimalHalfWidth" => Some(value.to_string()),
        "decimalZero" => Some(if value < 0 {
            format!("-{:02}", value.unsigned_abs())
        } else {
            format!("{value:02}")
        }),
        "decimalFullWidth" => Some(
            value
                .to_string()
                .chars()
                .map(|ch| {
                    ch.to_digit(10)
                        .and_then(|n| char::from_u32(0xff10 + n))
                        .unwrap_or(ch)
                })
                .collect(),
        ),
        "upperRoman" | "lowerRoman" => roman(value).map(|s| {
            if format == "lowerRoman" {
                s.to_ascii_lowercase()
            } else {
                s
            }
        }),
        "upperLetter" | "lowerLetter" => {
            // After Z, Word repeats the same symbol: AA, BB, ..., ZZ, AAA.
            let index = u32::try_from(value).ok()?.checked_sub(1)?;
            let count = index / 26 + 1;
            let first = if format == "upperLetter" { 'A' } else { 'a' };
            let letter = char::from_u32(u32::from(first) + index % 26)?;
            (count <= 4096).then(|| std::iter::repeat_n(letter, count as usize).collect())
        }
        "decimalEnclosedCircle" => match value {
            0 => Some("⓪".to_owned()),
            1..=20 => enclosed_digit(value, 1, 20, 0x2460),
            21..=35 => enclosed_digit(value, 21, 35, 0x3251),
            36..=50 => enclosed_digit(value, 36, 50, 0x32b1),
            _ => None,
        },
        "decimalEnclosedCircleChinese" => {
            enclosed_digit(value, 1, 10, 0x2460).or_else(|| Some(value.to_string()))
        }
        "decimalEnclosedParen" => enclosed_digit(value, 1, 20, 0x2474),
        "decimalEnclosedFullstop" => enclosed_digit(value, 1, 20, 0x2488),
        "chineseCounting" => chinese_counting(value),
        "none" | "bullet" => Some(String::new()),
        _ => None,
    }
}

fn enclosed_digit(value: i64, first: i64, last: i64, base: u32) -> Option<String> {
    if !(first..=last).contains(&value) {
        return None;
    }
    char::from_u32(base + (value - first) as u32).map(|symbol| symbol.to_string())
}

fn roman(value: i64) -> Option<String> {
    if !(1..=3999).contains(&value) {
        return None;
    }
    let mut remaining = value;
    let mut output = String::new();
    for (number, symbol) in [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ] {
        for _ in 0..remaining / number {
            output.push_str(symbol);
        }
        remaining %= number;
    }
    Some(output)
}

fn chinese_counting(value: i64) -> Option<String> {
    // The short Chinese counting sequence changes notation above 99.
    if !(1..=99).contains(&value) {
        return None;
    }
    let digits = ['零', '一', '二', '三', '四', '五', '六', '七', '八', '九'];
    let mut text = String::new();
    if value >= 20 {
        text.push(digits[(value / 10) as usize]);
    }
    if value >= 10 {
        text.push('十');
    }
    if value % 10 != 0 {
        text.push(digits[(value % 10) as usize]);
    }
    Some(text)
}
