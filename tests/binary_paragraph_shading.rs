//! Verify the two paragraph shading widths and ordered overrides.

use wpsio::{BinaryColorRef, BinaryFormatting, BinaryParagraphShading, BinaryShading, ParaAttr, Sprm};

fn op(opcode: u16, operand: &[u8]) -> Sprm {
    Sprm {
        opcode,
        operand: operand.to_vec(),
    }
}

#[test]
fn legacy_and_modern_shading_are_distinct_in_the_property_cascade() {
    let legacy = op(0x442d, &[0, 1]);
    let modern = op(0xc64d, &[10, 1, 2, 3, 0, 0, 0, 0, 255, 255, 255]);
    let omitted = op(0xc64d, &[]);
    let shade = BinaryShading {
        foreground: BinaryColorRef::Rgb([1, 2, 3]),
        background: BinaryColorRef::Automatic,
        pattern: 0xffff,
    };
    assert_eq!(legacy.paragraph_attribute(), Some(ParaAttr::Shading(256)));
    assert_eq!(modern.paragraph_attribute(), Some(ParaAttr::ModernShading(shade)));
    assert_eq!(omitted.paragraph_attribute(), None);

    let mut formatting = BinaryFormatting {
        paragraph_style: 0,
        character_style: None,
        paragraph: vec![legacy.clone(), modern, omitted],
        character: vec![],
    };
    assert_eq!(
        formatting.paragraph_shading().ok(),
        Some(Some(BinaryParagraphShading::Modern(shade))),
    );
    formatting.paragraph.push(legacy);
    assert!(matches!(formatting.paragraph_shading(), Ok(Some(BinaryParagraphShading::Legacy(256)))));
    for invalid in [op(0x442d, &[0]), op(0xc64d, &[10, 0, 0]), op(0xc64d, &[9; 11])] {
        assert_eq!(invalid.paragraph_attribute(), None);
        formatting.paragraph.push(invalid);
        assert!(formatting.paragraph_shading().is_err());
        formatting.paragraph.pop();
    }
}
