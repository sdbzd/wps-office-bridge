//! Exercise ordered character shading independently from other color properties.

use wpsio::{
    BinaryCharacterShading::{Legacy, Modern},
    BinaryColorRef::{Automatic, Rgb},
    BinaryFormatting, BinaryHighlight, BinaryShading, CharAttr, Sprm,
};

fn op(opcode: u16, operand: &[u8]) -> Sprm {
    Sprm {
        opcode,
        operand: operand.to_vec(),
    }
}

#[test]
fn character_shading_resolves_layers_without_leaking_other_color_properties() {
    let legacy = op(0x4866, &[0, 1]);
    let modern = op(0xca71, &[10, 1, 2, 3, 0, 0, 0, 0, 255, 255, 255]);
    let shade = BinaryShading {
        foreground: Rgb([1, 2, 3]),
        background: Automatic,
        pattern: 0xffff,
    };
    assert_eq!(legacy.attribute(), Some(CharAttr::Shading(Legacy(256))));
    assert_eq!(modern.attribute(), Some(CharAttr::Shading(Modern(shade))));
    assert_eq!(modern.paragraph_attribute(), None);

    let mut format = BinaryFormatting {
        paragraph_style: 0,
        character_style: None,
        paragraph: vec![op(0x442d, &[0, 1])],
        character: vec![op(0x6870, &[0, 0, 0, 0]), op(0x2a0c, &[0])],
    };
    assert!(matches!(format.character_shading(), Ok(None)));
    format.character.extend([legacy.clone(), modern, op(0xca71, &[])]);
    assert!(matches!(format.character_shading(), Ok(Some(Modern(value))) if value == shade));
    assert!(matches!(format.character_highlight(), Ok(Some(BinaryHighlight::Cleared))));
    assert!(matches!(format.character_color(), Ok(Some(Rgb([0, 0, 0])))));
    format.character.push(legacy);
    assert!(matches!(format.character_shading(), Ok(Some(Legacy(256)))));
    for invalid in [op(0x4866, &[0]), op(0xca71, &[10, 1, 2]), op(0xca71, &[9; 11])] {
        assert!(invalid.attribute().is_none());
        format.character.push(invalid);
        assert!(format.character_shading().is_err());
        format.character.pop();
    }
}
