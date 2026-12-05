//! Guard the signed, unsigned, and independently resettable spacing fields.

use wpsio::{BinaryCharacterSpacing, BinaryFormatting, CharAttr, Sprm};

fn op(opcode: u16, value: u16) -> Sprm {
    Sprm { opcode, operand: value.to_le_bytes().to_vec() }
}

#[test]
fn character_spacing_keeps_three_independent_units() {
    const TRACKING: u16 = 0x8840;
    const SCALE: u16 = 0x4852;
    const KERNING: u16 = 0x484b;
    let minus = op(TRACKING, u16::from_le_bytes((-31680_i16).to_le_bytes()));
    let scale = op(SCALE, 135);
    let kern = op(KERNING, 44);
    assert_eq!(minus.attribute(), Some(CharAttr::TrackingTwips(-31680)));
    assert_eq!(scale.attribute(), Some(CharAttr::HorizontalScalePercent(135)));
    assert_eq!(kern.attribute(), Some(CharAttr::KerningMinHalfPoints(44)));

    let mut format = BinaryFormatting {
        paragraph_style: 0,
        character_style: None,
        paragraph: vec![op(TRACKING, 44)],
        character: vec![],
    };
    assert_eq!(format.character_spacing().ok(), Some(BinaryCharacterSpacing::default()));
    format.character.extend([minus, scale, kern, op(KERNING, 0), Sprm { opcode: SCALE, operand: vec![] }]);
    assert_eq!(format.character_spacing().ok(), Some(BinaryCharacterSpacing {
        tracking_twips: Some(-31680), scale_percent: Some(135), kerning_min_half_points: Some(0),
    }));
    for bad in [op(TRACKING, 31681), op(SCALE, 0), op(SCALE, 601), op(KERNING, 3277),
        Sprm { opcode: KERNING, operand: vec![0] }] {
        assert_eq!(bad.attribute(), None);
        format.character.push(bad);
        assert!(format.character_spacing().is_err());
        format.character.pop();
    }
}
