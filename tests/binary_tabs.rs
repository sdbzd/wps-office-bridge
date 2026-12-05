#![allow(clippy::unwrap_used)]
use wpsio::{BinaryFormatting, BinaryTabAlignment as Align, BinaryTabLeader as Leader, BinaryTabStop, Sprm};

#[test]
fn tab_layers_apply_signed_positions_tolerance_and_leaders() {
    let ops = |opcode, operand: &[u8]| Sprm { opcode, operand: operand.to_vec() };
    let mut props = BinaryFormatting {
        paragraph_style: 0, character_style: None, character: Vec::new(),
        paragraph: vec![
            // Add -100 (left), 100 (center), 200 (right), and 230 (right).
            ops(0xc60d, &[14, 0, 4, 156, 255, 100, 0, 200, 0, 230, 0, 0, 1, 2, 2]),
            // Remove around 75, including the stop at 100. Add a decimal leader at 100.
            ops(0xc60d, &[7, 1, 75, 0, 1, 100, 0, 11]),
            // Extended form with a 40-twip tolerance removes both 200 and 230.
            // Its new bar tab must not use the encoded underscore leader.
            ops(0xc615, &[255, 1, 220, 0, 40, 0, 1, 44, 1, 28]),
        ],
    };
    assert_eq!(
        props.custom_tab_stops().unwrap(),
        [
            BinaryTabStop { position_twips: -100, alignment: Align::Left, leader: Leader::None },
            BinaryTabStop { position_twips: 100, alignment: Align::Decimal, leader: Leader::Dot },
            BinaryTabStop { position_twips: 300, alignment: Align::Bar, leader: Leader::None },
        ]
    );
    props.paragraph.push(ops(0xc60d, &[5, 0, 1, 44]));
    assert!(props.custom_tab_stops().is_err());
}
