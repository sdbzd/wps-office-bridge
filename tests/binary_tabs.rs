#![allow(clippy::unwrap_used)]
use wpsio::{BinaryFormatting, BinaryTabAlignment as Align, BinaryTabLeader as Leader, BinaryTabStop, Sprm};

#[test]
fn tab_layers_apply_signed_positions_tolerance_and_leaders() {
    let ops = |opcode, operand: &[u8]| Sprm { opcode, operand: operand.to_vec() };
    let mut props = BinaryFormatting {
        paragraph_style: 0, character_style: None, character: Vec::new(),
        paragraph: vec![
            // Stops just inside and outside both deletion radii.
            ops(0xc60d, &[
                26, 0, 8, 156, 255, 49, 0, 50, 0, 100, 0,
                179, 0, 180, 0, 200, 0, 230, 0,
                0, 0, 0, 1, 0, 0, 2, 2,
            ]),
            // Default 25-twip tolerance: 49 survives, 50 is deleted.
            ops(0xc60d, &[7, 1, 75, 0, 1, 100, 0, 11]),
            // Extended 40-twip tolerance: 179 survives, 180 is deleted.
            // Its new bar tab must not use the encoded underscore leader.
            ops(0xc615, &[255, 1, 220, 0, 40, 0, 1, 44, 1, 28]),
        ],
    };
    assert_eq!(
        props.custom_tab_stops().unwrap(),
        [
            BinaryTabStop { position_twips: -100, alignment: Align::Left, leader: Leader::None },
            BinaryTabStop { position_twips: 49, alignment: Align::Left, leader: Leader::None },
            BinaryTabStop { position_twips: 100, alignment: Align::Decimal, leader: Leader::Dot },
            BinaryTabStop { position_twips: 179, alignment: Align::Left, leader: Leader::None },
            BinaryTabStop { position_twips: 300, alignment: Align::Bar, leader: Leader::None },
        ]
    );
    props.paragraph.push(ops(0xc60d, &[5, 0, 1, 44]));
    assert!(props.custom_tab_stops().is_err());
}
