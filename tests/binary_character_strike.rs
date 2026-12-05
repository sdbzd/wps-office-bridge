use wpsio::{BinaryCharacterStrike, BinaryFormatting, CharAttr, Sprm};

fn toggle(opcode: u16, value: u8) -> Sprm {
    Sprm { opcode, operand: vec![value] }
}

#[test]
fn strike_does_not_turn_relative_or_invalid_values_on() {
    for opcode in [0x0837, 0x2a53] {
        for operand in [2, 0x80, 0x81] {
            assert!(toggle(opcode, operand).attribute().is_none());
        }
    }
    assert_eq!(toggle(0x0837, 1).attribute(), Some(CharAttr::Strike(true)));
    assert_eq!(toggle(0x2a53, 0).attribute(), Some(CharAttr::DoubleStrike(false)));
}

#[test]
fn strike_keeps_independent_settings_and_explicit_reset() {
    let mut format = BinaryFormatting {
        paragraph_style: 0,
        character_style: None,
        paragraph: vec![],
        character: vec![],
    };
    assert_eq!(format.character_strike().ok(), Some(BinaryCharacterStrike::default()));
    format.character.extend([toggle(0x0837, 1), toggle(0x2a53, 1), toggle(0x0837, 0)]);
    assert_eq!(
        format.character_strike().ok(),
        Some(BinaryCharacterStrike { single: Some(false), double: Some(true) })
    );
    format.character.push(toggle(0x2a53, 0x81));
    assert!(format.character_strike().is_err());
}
