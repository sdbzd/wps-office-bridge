use wpsio::{BinaryCharacterVisibility, BinaryFormatting, CharAttr, Sprm};

fn op(opcode: u16, operand: &[u8]) -> Sprm {
    Sprm { opcode, operand: operand.to_vec() }
}

#[test]
fn relative_visibility_operands_are_not_absolute_true() {
    for opcode in [0x083a, 0x083b, 0x083c] {
        for byte in [0x02, 0x80, 0x81] {
            assert!(op(opcode, &[byte]).attribute().is_none(), "opcode {opcode:04x}, byte {byte}");
        }
    }
    assert_eq!(op(0x083b, &[0]).attribute(), Some(CharAttr::AllCaps(false)));
    assert_eq!(op(0x286f, &[1]).attribute(), None);
}

#[test]
fn visibility_reports_absent_false_and_true_as_distinct() {
    let mut format = BinaryFormatting {
        paragraph_style: 0,
        character_style: None,
        paragraph: vec![],
        character: vec![
            op(0x083b, &[1]),
            op(0x083b, &[0]),
            op(0x083c, &[1]),
            op(0x286f, &[1]),
        ],
    };
    assert_eq!(format.character_visibility().ok(), Some(BinaryCharacterVisibility {
        all_caps: Some(false),
        small_caps: None,
        hidden: Some(true),
    }));
    format.character.push(op(0x083a, &[0x80]));
    assert!(format.character_visibility().is_err());
}
