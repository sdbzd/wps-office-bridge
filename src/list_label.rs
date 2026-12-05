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
        "numberInDash" => Some(format!("- {value} -")),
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
        "chineseCounting" => {
            if value >= 100 {
                Some(
                    value
                        .to_string()
                        .bytes()
                        .map(|digit| CHINESE_DIGITS[(digit - b'0') as usize])
                        .collect(),
                )
            } else {
                chinese_grouped(
                    value,
                    &CHINESE_DIGITS,
                    &[' ', '十', '百', '千'],
                    '万',
                    false,
                )
            }
        }
        "chineseCountingThousand" => chinese_grouped(
            value,
            &CHINESE_DIGITS,
            &[' ', '十', '百', '千'],
            '万',
            false,
        ),
        "chineseLegalSimplified" => chinese_grouped(
            value,
            &['零', '壹', '贰', '叁', '肆', '伍', '陆', '柒', '捌', '玖'],
            &[' ', '拾', '佰', '仟'],
            '萬',
            true,
        ),
        "ideographLegalTraditional" => chinese_grouped(
            value,
            &['零', '壹', '貳', '叁', '肆', '伍', '陸', '柒', '捌', '玖'],
            &[' ', '拾', '佰', '仟'],
            '萬',
            true,
        ),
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

const CHINESE_DIGITS: [char; 10] = ['○', '一', '二', '三', '四', '五', '六', '七', '八', '九'];

fn chinese_grouped(
    value: i64,
    digits: &[char; 10],
    units: &[char; 4],
    myriad: char,
    explicit_ten: bool,
) -> Option<String> {
    if value < 0 {
        return None;
    }
    if value > 999_999 {
        return Some(String::new());
    }
    if value == 0 {
        return Some("零".to_owned());
    }
    let mut output = String::new();
    let mut value = value as u32;
    let head = value / 10_000;
    if head != 0 {
        chinese_segment(&mut output, head, digits, units, explicit_ten);
        output.push(myriad);
        value %= 10_000;
        if (1..1_000).contains(&value) {
            output.push('零');
        }
    }
    chinese_segment(&mut output, value, digits, units, explicit_ten);
    Some(output)
}

fn chinese_segment(
    output: &mut String,
    mut value: u32,
    digits: &[char; 10],
    units: &[char; 4],
    explicit_ten: bool,
) {
    let mut pending_zero = false;
    for (exponent, divisor) in [(3, 1000), (2, 100), (1, 10), (0, 1)] {
        let digit = value / divisor;
        value %= divisor;
        if digit == 0 {
            pending_zero |= !output.is_empty() && value != 0;
            continue;
        }
        if pending_zero && !output.ends_with('零') {
            output.push('零');
        }
        let omit_initial_one = exponent == 1 && digit == 1 && output.is_empty() && !explicit_ten;
        if !omit_initial_one {
            output.push(digits[digit as usize]);
        }
        if exponent != 0 {
            output.push(units[exponent]);
        }
        pending_zero = false;
    }
}

#[cfg(test)]
mod tests {
    use super::format_number;

    #[test]
    fn chinese_numbering_formats_count_by_digits_or_units() {
        for (format, value, expected) in [
            ("chineseCounting", 12, "十二"),
            ("chineseCounting", 101, "一○一"),
            ("chineseCountingThousand", 101, "一百零一"),
            ("chineseCountingThousand", 1003, "一千零三"),
            ("chineseCountingThousand", 10001, "一万零一"),
            ("chineseCountingThousand", 21010, "二万一千零一十"),
            ("chineseLegalSimplified", 10, "壹拾"),
            ("chineseLegalSimplified", 104020, "壹拾萬肆仟零贰拾"),
            ("ideographLegalTraditional", 30006, "叁萬零陸"),
            ("ideographLegalTraditional", 0, "零"),
            ("chineseLegalSimplified", 1000000, ""),
        ] {
            assert_eq!(
                format_number(format, value).as_deref(),
                Some(expected),
                "{format}: {value}"
            );
        }
    }
}
