//! Verify Brc width, independent sides, and ordered legacy and modern overrides.

use wpsio::{
    BinaryColorRef, BinaryFormatting, BinaryParagraphBorder, BinaryParagraphBorderSide,
    BinaryParagraphBorderStyle, ParaAttr, Sprm,
};

fn op(opcode: u16, operand: &[u8]) -> Sprm {
    Sprm { opcode, operand: operand.to_vec() }
}

#[test]
fn paragraph_border_overrides_preserve_side_and_value() {
    let old = op(0x6424, &[4, 1, 0, 1]);
    let modern = op(0xc64e, &[8, 1, 2, 3, 0, 4, 1, 0x67, 0]);
    let stored = BinaryParagraphBorderStyle::Specified {
        color: BinaryColorRef::Rgb([1, 2, 3]),
        line_type: 1,
        raw_width: 4,
        spacing_points: 7,
        shadow: true,
        frame: true,
    };
    assert_eq!(modern.paragraph_attribute(), Some(ParaAttr::ModernParagraphBorder {
        side: BinaryParagraphBorderSide::Top, border: stored,
    }));

    let mut format = BinaryFormatting {
        paragraph_style: 0,
        character_style: None,
        paragraph: vec![old.clone(), modern, op(0xc64e, &[]), op(0x6427, &[0; 4])],
        character: vec![],
    };
    assert!(matches!(format.paragraph_borders(), Ok(borders)
        if borders.top == Some(BinaryParagraphBorder::Modern(stored))
        && borders.left.is_none()
        && borders.right == Some(BinaryParagraphBorder::Legacy(0))
    ));
    format.paragraph.push(old);
    assert!(matches!(format.paragraph_borders(), Ok(borders)
        if borders.top == Some(BinaryParagraphBorder::Legacy(0x0100_0104))
    ));
    for invalid in [op(0xc64e, &[8, 0]), op(0xc64e, &[7; 9])] {
        assert_eq!(invalid.paragraph_attribute(), None);
        format.paragraph.push(invalid);
        assert!(format.paragraph_borders().is_err());
        format.paragraph.pop();
    }
}
