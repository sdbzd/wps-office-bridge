//! Boundary checks and a SHA-pinned WPS sample for East Asian paragraph preferences.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::{env, fs, path::Path};
use wpsio::{BinaryFormatting, Sprm, WriterSource, text_layout::BinaryParagraphTypography};

#[test]
fn paragraph_typography_preserves_each_setting_and_validates_bool8() {
    let mut f = BinaryFormatting {
        paragraph_style: 0,
        character_style: None,
        paragraph: vec![],
        character: vec![Sprm { opcode: 0x0868, operand: vec![1] }],
    };
    assert_eq!(f.paragraph_typography().unwrap(), BinaryParagraphTypography::default());
    f.paragraph = (0x2433..=0x2438)
        .map(|opcode| Sprm { opcode, operand: vec![(opcode & 1) as u8] })
        .collect();
    assert_eq!(
        f.paragraph_typography().unwrap(),
        BinaryParagraphTypography {
            kinsoku: Some(true),
            word_wrap: Some(false),
            overflow_punctuation: Some(true),
            compact_line_start_punctuation: Some(false),
            auto_space_latin: Some(true),
            auto_space_numbers: Some(false),
        }
    );
    // A later value clears only its own preference, not line-start punctuation.
    f.paragraph.push(Sprm { opcode: 0x2435, operand: vec![0] });
    let cleared = f.paragraph_typography().unwrap();
    assert_eq!(cleared.overflow_punctuation, Some(false));
    assert_eq!(cleared.compact_line_start_punctuation, Some(false));
    for bad in [vec![], vec![2], vec![0x81], vec![0, 1]] {
        f.paragraph.last_mut().unwrap().operand = bad;
        assert!(f.paragraph_typography().is_err());
    }
}

#[test]
#[ignore = "requires the pinned native Huangshi typography sample"]
fn native_huangshi_stores_line_end_and_line_start_preferences_independently() {
    let dir = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    let bytes = fs::read(Path::new(&dir).join("huangshi-typography.wps")).unwrap();
    let WriterSource::Binary(source) = WriterSource::from_bytes(&bytes).unwrap() else {
        panic!("expected native binary WPS");
    };
    let doc = source.document();
    assert_eq!(doc.fib.ccp_text, 2904);
    assert!(doc.read_binary_kinsoku().unwrap().is_none());
    let faces = doc.formatting().unwrap();
    let units: Vec<_> = doc.text.encode_utf16().collect();
    let enabled = BinaryParagraphTypography {
        kinsoku: Some(true),
        word_wrap: Some(true),
        overflow_punctuation: Some(true),
        compact_line_start_punctuation: Some(false),
        auto_space_latin: Some(true),
        auto_space_numbers: Some(true),
    };
    for (cp, prefix, expected, grid) in [
        (51, "大冶市", enabled, Some(true)),
        (103, "《黄石市推进", enabled, Some(true)),
        (239, "为深入贯彻落实", BinaryParagraphTypography::default(), None),
    ] {
        assert!(units[cp as usize..].starts_with(&prefix.encode_utf16().collect::<Vec<_>>()));
        let layer = faces.resolve_at(doc, cp).unwrap();
        assert_eq!(layer.paragraph_typography().unwrap(), expected, "CP {cp}");
        assert_eq!(layer.paragraph_grid_override().unwrap(), grid, "CP {cp}");
    }
    assert_eq!(source.to_bytes().unwrap().as_ref(), bytes);
}

#[test]
#[ignore = "requires the two pinned native Huangshi WPS samples"]
fn native_huangshi_document_compression_is_not_punctuation_kerning() {
    use wpsio::text_layout::{
        BinaryDocumentTypography, BinaryGridPunctuationCompatibility, BinaryPunctuationCompression,
    };
    let dir = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    for (name, kern_punctuation, compression, suppress) in [
        ("huangshi-grid.wps", true, BinaryPunctuationCompression::None, false),
        (
            "huangshi-typography.wps", false, BinaryPunctuationCompression::Punctuation, true,
        ),
    ] {
        let bytes = fs::read(Path::new(&dir).join(name)).unwrap();
        let WriterSource::Binary(source) = WriterSource::from_bytes(&bytes).unwrap() else {
            panic!("expected native binary WPS");
        };
        let doc = source.document();
        assert_eq!(doc.read_binary_kinsoku().unwrap(), None, "{name}");
        assert_eq!(
            doc.read_binary_document_typography().unwrap(),
            Some(BinaryDocumentTypography {
                kern_punctuation,
                compression,
                grid_compatibility: Some(BinaryGridPunctuationCompatibility {
                    suppress_hanging_punctuation: suppress,
                    suppress_asian_character_compression: suppress,
                }),
            }),
            "{name}"
        );
        assert_eq!(source.to_bytes().unwrap().as_ref(), bytes, "{name}");
    }
}
