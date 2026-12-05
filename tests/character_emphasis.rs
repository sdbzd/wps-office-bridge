#![allow(clippy::unwrap_used)]

use wpsio::{BinaryFormatting, EmphasisMark, Sprm};

#[test]
fn binary_emphasis_keeps_absence_clear_and_unknown_distinct() {
    let mut format = BinaryFormatting {
        paragraph_style: 0,
        character_style: None,
        paragraph: vec![],
        character: vec![],
    };
    assert_eq!(format.character_emphasis().unwrap(), None);
    for (value, mark) in [
        (1, EmphasisMark::Dot),
        (2, EmphasisMark::Comma),
        (3, EmphasisMark::Circle),
        (4, EmphasisMark::UnderDot),
        (0, EmphasisMark::Cleared),
        (0xff, EmphasisMark::OtherBinary(0xff)),
    ] {
        format.character.push(Sprm { opcode: 0x2a34, operand: vec![value] });
        format.character.push(Sprm { opcode: 0x2a3e, operand: vec![1] });
        assert_eq!(format.character_emphasis().unwrap(), Some(mark));
    }
    for operand in [vec![], vec![0, 1]] {
        format.character.push(Sprm { opcode: 0x2a34, operand });
        assert!(format.character_emphasis().is_err());
    }
}
