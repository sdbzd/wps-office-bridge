//! Regression coverage for binary highlight and independent color properties.

use wpsio::{BinaryFormatting, BinaryHighlight, CharAttr, Sprm, sprm::win32::Color};

fn op(opcode: u16, operand: &[u8]) -> Sprm {
    Sprm { opcode, operand: operand.to_vec() }
}

#[test]
fn highlight_uses_character_layers_and_does_not_confuse_color_or_shading() {
    let font_color = op(0x2a42, &[6]);
    assert_eq!(font_color.attribute(), Some(CharAttr::Color(Color { r: 255, g: 0, b: 0 })));
    let mut format = BinaryFormatting {
        paragraph_style: 0,
        character_style: None,
        paragraph: vec![op(0x2a0c, &[7])],
        character: vec![font_color, op(0xca71, &[10, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0])],
    };
    assert!(matches!(format.character_highlight(), Ok(None)));

    format.character.extend([op(0x2a0c, &[7]), op(0x2a0c, &[])]);
    assert_eq!(
        format.character_highlight().ok(),
        Some(Some(BinaryHighlight::Color(Color { r: 255, g: 255, b: 0 }))),
    );
    format.character.push(op(0x2a0c, &[0]));
    assert!(matches!(format.character_highlight(), Ok(Some(BinaryHighlight::Cleared))));
    for invalid in [op(0x2a0c, &[17]), op(0x2a0c, &[7, 0])] {
        assert_eq!(invalid.attribute(), None);
        format.character.push(invalid);
        assert!(format.character_highlight().is_err());
        format.character.pop();
    }
}
