//! Paragraph operand units and signedness from MS-DOC §2.6.2.

use wpsio::{ParaAttr, Sprm};

#[test]
fn character_indents_and_line_based_spacing_use_signed_two_byte_operands() {
    for (opcode, value, expected) in [
        (0x4455, -1i16, ParaAttr::IndentRightChars(-1)),
        (0x4456, 200, ParaAttr::IndentLeftChars(200)),
        (0x4457, -100, ParaAttr::IndentFirstChars(-100)),
        (0x4458, -20, ParaAttr::LineSpacingBefore(-20)),
        (0x4459, -1, ParaAttr::LineSpacingAfter(-1)),
        (0x4459, 0, ParaAttr::LineSpacingAfter(0)),
    ] {
        let raw = value.to_le_bytes();
        for invalid in [vec![], vec![raw[0]], [raw.as_slice(), &[0, 0]].concat()] {
            let property = Sprm { opcode, operand: invalid };
            assert_eq!(property.paragraph_attribute(), None, "{opcode:04x}");
        }
        let property = Sprm { opcode, operand: raw.to_vec() };
        assert_eq!(property.paragraph_attribute(), Some(expected), "{opcode:04x}");
    }
}
