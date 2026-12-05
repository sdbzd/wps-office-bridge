use wpsio::layout::{
    BinaryPageBorder, BinaryPageBorderDepth, BinaryPageBorderOffset, BinaryPageBorderPlacement,
    BinaryPageBorderScope, BinaryPageBorders, SectionLayout,
};
use wpsio::{BinaryColorRef, BinaryParagraphBorderStyle, Sprm};

fn modifier(opcode: u16, operand: &[u8]) -> Sprm {
    Sprm { opcode, operand: operand.to_vec() }
}

#[test]
fn page_borders_keep_edge_and_placement_overrides_independent() {
    let mut section = SectionLayout { cp: 0..1, sepx_offset: None, modifiers: vec![] };
    assert_eq!(section.page_borders().ok(), Some(BinaryPageBorders::default()));
    section.modifiers.extend([
        modifier(0x702b, &[1, 2, 3, 4]),
        modifier(0x702d, &[1, 3, 5, 7]),
        modifier(0xd234, &[8, 0xaa, 0xbb, 0xcc, 0, 12, 3, 0x49, 0]),
        modifier(0x522f, &[0, 0]),
        modifier(0xc64e, &[8, 1, 2, 3, 0, 4, 1, 0, 0]),
        modifier(0x522f, &[0x29, 0]),
    ]);
    assert_eq!(
        section.page_borders().ok(),
        Some(BinaryPageBorders {
            top: Some(BinaryPageBorder::Modern(BinaryParagraphBorderStyle::Specified {
                color: BinaryColorRef::Rgb([0xaa, 0xbb, 0xcc]),
                line_type: 3,
                raw_width: 12,
                spacing_points: 9,
                shadow: false,
                frame: true,
            })),
            left: None,
            bottom: Some(BinaryPageBorder::Legacy(0x07050301)),
            right: None,
            placement: Some(BinaryPageBorderPlacement {
                scope: BinaryPageBorderScope::FirstPageOnly,
                depth: BinaryPageBorderDepth::Behind,
                offset: BinaryPageBorderOffset::FromPageEdge,
                raw: 0x29,
            }),
        })
    );

    section.modifiers.push(modifier(0xd234, &[7, 0, 0]));
    assert!(section.page_borders().is_err());
    section.modifiers.push(modifier(0x702b, &[0, 0, 0, 0]));
    assert_eq!(section.page_borders().ok().and_then(|p| p.top), Some(BinaryPageBorder::Legacy(0)));
    section.modifiers.push(modifier(0x522f, &[0x77, 0x12]));
    assert_eq!(
        section.page_borders().ok().and_then(|p| p.placement),
        Some(BinaryPageBorderPlacement {
            scope: BinaryPageBorderScope::Other(7),
            depth: BinaryPageBorderDepth::Other(2),
            offset: BinaryPageBorderOffset::Other(3),
            raw: 0x1277,
        })
    );
    section.modifiers.push(modifier(0x522f, &[0]));
    assert!(section.page_borders().is_err());
}
