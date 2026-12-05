//! Verify that stored script mode and signed position do not overwrite one another.

use wpsio::{BinaryCharacterPosition, BinaryFormatting, BinaryScriptPosition, CharAttr, Sprm};

fn modifier(opcode: u16, operand: &[u8]) -> Sprm {
    Sprm { opcode, operand: operand.to_vec() }
}

#[test]
fn script_resets_and_baseline_overrides_remain_independent() {
    const SCRIPT: u16 = 0x2a48;
    const BASELINE: u16 = 0x4845;
    let raised = modifier(BASELINE, &3168_i16.to_le_bytes());
    let lowered = modifier(BASELINE, &(-3168_i16).to_le_bytes());
    let normal = modifier(SCRIPT, &[0]);
    assert_eq!(raised.attribute(), Some(CharAttr::BaselineHalfPoints(3168)));
    assert_eq!(normal.attribute(), Some(CharAttr::NormalScript));

    let mut format = BinaryFormatting {
        paragraph_style: 0,
        character_style: None,
        paragraph: vec![raised.clone()],
        character: vec![],
    };
    assert_eq!(format.character_position().ok(), Some(BinaryCharacterPosition::default()));

    format.character.extend([
        modifier(SCRIPT, &[2]), raised, lowered, normal, modifier(BASELINE, &[]),
    ]);
    assert_eq!(format.character_position().ok(), Some(BinaryCharacterPosition {
        script: Some(BinaryScriptPosition::Normal),
        baseline_half_points: Some(-3168),
    }));
    format.character.push(modifier(BASELINE, &[0, 0]));
    assert_eq!(format.character_position().ok().and_then(|p| p.baseline_half_points), Some(0));

    for invalid in [modifier(SCRIPT, &[3]), modifier(BASELINE, &[0]), modifier(BASELINE, &3169_i16.to_le_bytes())] {
        assert_eq!(invalid.attribute(), None);
        format.character.push(invalid);
        assert!(format.character_position().is_err());
        format.character.pop();
    }
}
