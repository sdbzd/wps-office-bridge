//! Opt-in write/readback on a WPS Writer-saved binary file with a direct drop cap.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{env, fs};
use wpsio::WriterSource;

#[test]
#[ignore = "requires a WPS Writer-saved binary file and the drop-cap paragraph mark CP"]
fn native_drop_cap_edit_is_reversible() {
    let path = env::var_os("WPSIO_DROP_CAP_SAMPLE").expect("set WPSIO_DROP_CAP_SAMPLE");
    let cp: u32 = env::var("WPSIO_DROP_CAP_CP")
        .expect("set WPSIO_DROP_CAP_CP to the UTF-16 paragraph mark position")
        .parse()
        .expect("WPSIO_DROP_CAP_CP must be an unsigned integer");
    let original = fs::read(path).expect("read native WPS drop-cap fixture");
    let WriterSource::Binary(mut writer) = WriterSource::from_bytes(&original).unwrap() else {
        panic!("expected native binary WPS, not OOXML");
    };
    let doc = writer.document();
    assert!(
        doc.container.get("WpsCustomData").is_some(),
        "fixture lacks the WPS Writer native data stream"
    );
    let old = doc
        .resolve_formatting_at(cp)
        .unwrap()
        .drop_cap()
        .unwrap()
        .expect("fixture has no effective drop cap at the selected CP");
    let changed = wpsio::BinaryDropCap {
        lines_to_drop: if old.lines_to_drop == 3 { 4 } else { 3 },
        ..old
    };
    let text = doc.text.clone();
    writer.set_drop_cap(cp, changed).unwrap();
    let output = writer.to_bytes().unwrap();
    assert_eq!(output.len(), original.len());
    assert_eq!(
        output.iter().zip(&original).filter(|(a, b)| a != b).count(),
        1,
        "changing only the drop-cap line count must change exactly one byte"
    );

    let WriterSource::Binary(mut reopened) = WriterSource::from_bytes(&output).unwrap() else {
        panic!("edited fixture changed format");
    };
    assert_eq!(reopened.document().text, text);
    let actual = reopened
        .document()
        .resolve_formatting_at(cp)
        .unwrap()
        .drop_cap()
        .unwrap();
    assert_eq!(actual, Some(changed));
    reopened.set_drop_cap(cp, old).unwrap();
    assert_eq!(reopened.to_bytes().unwrap().as_ref(), original);
}
