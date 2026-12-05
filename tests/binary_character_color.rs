//! Ensure automatic text colors remain effective overrides.

use wpsio::{BinaryColorRef, BinaryFormatting, CharAttr, Sprm, sprm::win32::Color};

fn property(opcode: u16, operand: &[u8]) -> Sprm {
    Sprm { opcode, operand: operand.to_vec() }
}

#[test]
fn character_color_keeps_auto_as_an_override() {
    const INDEXED: u16 = 0x2a42;
    const FULL: u16 = 0x6870;
    let mut format = BinaryFormatting {
        paragraph_style: 0,
        character_style: None,
        paragraph: vec![property(INDEXED, &[6])],
        character: vec![property(0x2a0c, &[7])],
    };
    assert!(matches!(format.character_color(), Ok(None)));

    for (op, expected, simple) in [
        (property(INDEXED, &[6]), BinaryColorRef::Rgb([255, 0, 0]),
            Some(CharAttr::Color(Color { r: 255, g: 0, b: 0 }))),
        (property(FULL, &[0, 66, 118, 0]), BinaryColorRef::Rgb([0, 66, 118]),
            Some(CharAttr::Color(Color { r: 0, g: 66, b: 118 }))),
        (property(INDEXED, &[0]), BinaryColorRef::Automatic, Some(CharAttr::AutomaticColor)),
        (property(FULL, &[0, 0, 0, 0]), BinaryColorRef::Rgb([0; 3]),
            Some(CharAttr::Color(Color { r: 0, g: 0, b: 0 }))),
        (property(FULL, &[0, 0, 0, 255]), BinaryColorRef::Automatic, Some(CharAttr::AutomaticColor)),
        (property(FULL, &[1, 2, 3, 2]), BinaryColorRef::Other(0x0203_0201), None),
    ] {
        assert_eq!(op.attribute(), simple);
        format.character.extend([op, property(FULL, &[])]);
        assert_eq!(format.character_color().ok(), Some(Some(expected)));
    }

    for invalid in [property(INDEXED, &[17]), property(INDEXED, &[0, 0]), property(FULL, &[1, 2, 3])] {
        assert_eq!(invalid.attribute(), None);
        format.character.push(invalid);
        assert!(format.character_color().is_err());
        format.character.pop();
    }
}
