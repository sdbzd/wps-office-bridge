//! Check effective line-spacing precedence without relying on external samples.

use wpsio::{BinaryFormatting, BinaryLineSpacing, Sprm};

fn line(value: i16, flag: u16) -> Sprm {
    let mut operand = value.to_le_bytes().to_vec();
    operand.extend_from_slice(&flag.to_le_bytes());
    Sprm {
        opcode: 0x6412,
        operand,
    }
}

#[test]
fn line_spacing_resolves_latest_stored_rule_without_inventing_defaults() {
    use BinaryLineSpacing::{AtLeast, Exact, Multiple};

    let mut formatting = BinaryFormatting {
        paragraph_style: 0,
        character_style: None,
        paragraph: Vec::new(),
        character: vec![line(720, 1)],
    };
    assert!(matches!(formatting.line_spacing(), Ok(None)));

    formatting.paragraph = vec![
        line(240, 1),
        line(-31680, 1),
        Sprm {
            opcode: 0x6412,
            operand: vec![],
        },
        Sprm {
            opcode: 0x8411,
            operand: vec![1, 0],
        },
    ];
    assert!(matches!(formatting.line_spacing(), Ok(Some(Exact(31680)))));

    for (value, flag, expected) in [
        (0, 0, AtLeast(0)),
        (31680, 0, AtLeast(31680)),
        (0, 1, Multiple(0)),
        (281, 1, Multiple(281)),
    ] {
        formatting.paragraph.push(line(value, flag));
        assert_eq!(formatting.line_spacing().ok(), Some(Some(expected)));
    }

    for invalid in [
        line(-31681, 0),
        line(-32768, 0),
        line(31681, 0),
        line(-360, 2),
        Sprm {
            opcode: 0x6412,
            operand: vec![0, 0, 1],
        },
        Sprm {
            opcode: 0x6412,
            operand: vec![0, 0, 1, 0, 0],
        },
    ] {
        formatting.paragraph.push(invalid);
        assert!(formatting.line_spacing().is_err());
        formatting.paragraph.pop();
    }
}
