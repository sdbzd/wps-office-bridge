//! Exercise the stored underline variants and separate foreground colors.

use wpsio::{
    BinaryCharacterUnderline, BinaryColorRef::{Automatic, Rgb}, BinaryFormatting,
    BinaryUnderlineKind::{Cleared, DashLongHeavy, Double, Other, WavyDouble, WordsOnly},
    CharAttr, Sprm,
};

fn op(opcode: u16, operand: &[u8]) -> Sprm {
    Sprm { opcode, operand: operand.to_vec() }
}

#[test]
fn underline_shape_and_color_resolve_independently() {
    let mut format = BinaryFormatting {
        paragraph_style: 0,
        character_style: None,
        paragraph: vec![],
        character: vec![op(0x6870, &[11, 12, 13, 0])],
    };
    assert_eq!(format.character_underline().ok(), Some(BinaryCharacterUnderline::default()));
    for (kind_byte, expected) in [
        (2, WordsOnly),
        (3, Double),
        (0x2b, WavyDouble),
        (0x37, DashLongHeavy),
        (0xff, Other(0xff)),
    ] {
        format.character.push(op(0x2a3e, &[kind_byte]));
        assert_eq!(format.character_underline().map(|u| u.kind).ok(), Some(Some(expected)));
        assert_eq!(format.character.last().and_then(Sprm::attribute), Some(CharAttr::Underline(true)));
    }
    format.character.extend([op(0x6877, &[14, 15, 16, 0]), op(0x2a3e, &[0])]);
    assert_eq!(format.character_underline().ok(), Some(BinaryCharacterUnderline {
        kind: Some(Cleared),
        color: Some(Rgb([14, 15, 16])),
    }));
    assert_eq!(format.character.last().and_then(Sprm::attribute), Some(CharAttr::Underline(false)));
    format.character.extend([op(0x6877, &[0, 0, 0, 255]), op(0x2a3e, &[])]);
    assert_eq!(format.character_underline().map(|u| u.color).ok(), Some(Some(Automatic)));
    assert_eq!(format.character_underline().map(|u| u.kind).ok(), Some(Some(Cleared)));
    assert_eq!(format.character_color().ok(), Some(Some(Rgb([11, 12, 13]))));
    for malformed in [op(0x2a3e, &[1, 0]), op(0x6877, &[1, 2, 3])] {
        assert_eq!(malformed.attribute(), None);
        format.character.push(malformed);
        assert!(format.character_underline().is_err());
        format.character.pop();
    }
}
