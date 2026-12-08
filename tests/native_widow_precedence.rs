//! Paragraph pagination: preserve a valid explicit Bool8 instead of coercing malformed values.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::{env, fs, path::Path};
use wpsio::{BinaryFormatting, ParaAttr, Sprm, WriterSource};

const WIDOW: u16 = 0x2431;

fn setting(opcode: u16, operand: &[u8]) -> Sprm {
    Sprm { opcode, operand: operand.to_vec() }
}

#[test]
fn malformed_widow_does_not_override_an_explicit_setting_or_the_default() {
    let mut formatting = BinaryFormatting {
        paragraph_style: 0,
        character_style: None,
        paragraph: vec![setting(0x2406, &[1])],
        character: vec![],
    };
    assert!(formatting.page_flow().widow_control);
    for value in [&[][..], &[2], &[0x80], &[0x81], &[1, 0]] {
        let invalid = setting(WIDOW, value);
        assert!(invalid.paragraph_attribute().is_none(), "{value:?}");
        formatting.paragraph.push(setting(WIDOW, &[0]));
        formatting.paragraph.push(invalid);
        let flow = formatting.page_flow();
        assert!(!flow.widow_control, "{value:?} cannot override the earlier off");
        assert!(flow.keep_with_next);
    }
    formatting.paragraph.push(setting(WIDOW, &[1]));
    assert!(formatting.page_flow().widow_control);
    assert_eq!(setting(WIDOW, &[0]).paragraph_attribute(), Some(ParaAttr::WidowControl(false)));
    assert_eq!(setting(WIDOW, &[1]).paragraph_attribute(), Some(ParaAttr::WidowControl(true)));
    for opcode in [0x2405, 0x2406, 0x2407] {
        for invalid in [&[][..], &[2], &[0x80], &[1, 0]] {
            assert!(setting(opcode, invalid).paragraph_attribute().is_none());
            formatting.paragraph = vec![setting(opcode, &[1]), setting(opcode, invalid)];
            let f = formatting.page_flow();
            assert_eq!([f.keep_lines, f.keep_with_next, f.break_before],
                [opcode == 0x2405, opcode == 0x2406, opcode == 0x2407]);
            formatting.paragraph.push(setting(opcode, &[0]));
            let f = formatting.page_flow();
            assert_eq!([f.keep_lines, f.keep_with_next, f.break_before], [false; 3]);
        }
    }
}

#[test]
#[ignore = "requires the pinned native Huangshi pagination samples"]
fn native_widow_flags_match_composed_body_marks() {
    let root = env::var_os("WPSIO_NATIVE_PAGINATION_SAMPLES").expect("set WPSIO_NATIVE_PAGINATION_SAMPLES");
    let mut sum = [0usize; 3];
    for (name, expected) in [("city", [0, 28, 1]), ("drone", [0, 101, 0]), ("oct", [0, 25, 0]), ("opc", [0, 67, 0])] {
        let native = fs::read(Path::new(&root).join(format!("{name}.wps"))).unwrap();
        let WriterSource::Binary(source) = WriterSource::from_bytes(&native).unwrap() else {
            panic!("{name}: expected native binary source");
        };
        let doc = source.document();
        let formatting = doc.formatting().unwrap();
        let mut n = [0usize; 3];
        for (cp, _) in doc.text.encode_utf16().take(doc.fib.ccp_text as usize).enumerate().filter(|(_, c)| *c == 13) {
            let layer = formatting.resolve_at(doc, cp as u32).unwrap();
            let raw = layer.paragraph.iter().rev().find(|op| op.opcode == WIDOW);
            let actual = match raw.map(|op| op.operand.as_slice()) {
                None => None,
                Some([0]) => Some(false),
                Some([1]) => Some(true),
                Some(other) => panic!("{name}: unexpected stored value at CP {cp}: {other:?}"),
            };
            n[match actual { None => 0, Some(false) => 1, Some(true) => 2 }] += 1;
            assert_eq!(layer.page_flow().widow_control, actual.unwrap_or(true), "{name} at CP {cp}");
            if let Some(op) = raw {
                assert_eq!(op.paragraph_attribute(), actual.map(ParaAttr::WidowControl));
            }
        }
        assert_eq!(n, expected, "{name}: composed flags at the original paragraph marks");
        for i in 0..3 { sum[i] += n[i]; }
        println!("{name}: composed unset/off/on at body CR marks {n:?}");
        assert_eq!(source.to_bytes().unwrap().as_ref(), native, "{name}: source bytes preserved");
    }
    assert_eq!(sum, [0, 221, 1]);
}
