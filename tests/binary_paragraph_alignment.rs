//! Keep the two binary alignment opcode mappings and precedence separate.

use wpsio::{BinaryParagraphAlignment as Align, Sprm};

fn op(opcode: u16, operand: &[u8]) -> Sprm {
    Sprm {
        opcode,
        operand: operand.to_vec(),
    }
}

#[test]
fn paragraph_alignment_keeps_physical_and_logical_values_distinct() {
    const LEGACY: u16 = 0x2403;
    const MODERN: u16 = 0x2461;

    assert!(matches!(Align::from_property_group(&[]), Ok(None)));
    assert_eq!(
        Align::from_property_group(&[op(MODERN, &[4]), op(LEGACY, &[4])]).ok(),
        Some(Some(Align::Distributed)),
    );
    assert_eq!(
        Align::from_property_group(&[op(MODERN, &[4]), op(LEGACY, &[3])]).ok(),
        Some(Some(Align::LegacyJustifiedLow)),
    );

    for (opcode, variants) in [
        (LEGACY, &[
            Align::PhysicalLeft, Align::Center, Align::PhysicalRight,
            Align::LegacyJustifiedLow, Align::LegacyJustifiedMedium, Align::LegacyJustifiedHigh,
        ][..]),
        (MODERN, &[
            Align::Start, Align::Center, Align::End, Align::Justified, Align::Distributed,
            Align::MediumKashida, Align::Indented, Align::HighKashida, Align::LowKashida,
            Align::ThaiDistributed,
        ]),
    ] {
        for (code, &expected) in (0u8..).zip(variants) {
            let properties = [op(opcode, &[code]), op(LEGACY, &[])];
            assert_eq!(Align::from_property_group(&properties).ok(), Some(Some(expected)));
        }
    }

    for invalid in [
        op(LEGACY, &[6]),
        op(MODERN, &[10]),
        op(MODERN, &[0xff]),
        op(MODERN, &[4, 0]),
    ] {
        assert!(Align::from_property_group(&[op(MODERN, &[4]), invalid]).is_err());
    }
}
