//! Check refusal of encrypted and unsupported Writer inputs without decoding them.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{io::Cursor, path::Path};

use wpsio::{App, Payload, WpsError, WpsFormatError, WriterSource, identify};

fn make_compound(streams: &[&str]) -> Vec<u8> {
    let mut compound = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    for path in streams {
        if path.starts_with("/nested/") && !compound.is_storage("/nested") {
            compound.create_storage("/nested").unwrap();
        }
        let mut stream = compound.create_stream(path).unwrap();
        std::io::Write::write_all(&mut stream, &[0; 12]).unwrap();
    }
    compound.into_inner().into_inner()
}

#[test]
fn encrypted_package_requires_both_root_streams() {
    let wrapped = make_compound(&["/EncryptionInfo", "/EncryptedPackage"]);
    assert!(matches!(identify(&wrapped), Err(WpsError::Encrypted(_))));
    assert!(matches!(
        WriterSource::from_bytes(&wrapped),
        Err(WpsError::Encrypted(_))
    ));

    for paths in [
        &["/EncryptionInfo"][..],
        &["/EncryptedPackage"],
        &["/EncryptionInfo", "/nested/EncryptedPackage"],
        &["/nested/EncryptionInfo", "/nested/EncryptedPackage"],
    ] {
        assert!(matches!(
            identify(&make_compound(paths)),
            Err(WpsError::Format(WpsFormatError::MissingStream(_)))
        ));
    }

    let clear = make_compound(&["/WordDocument", "/EncryptionInfo", "/EncryptedPackage"]);
    let format = identify(&clear).unwrap();
    assert_eq!((format.app, format.payload), (App::Writer, Payload::MsDoc));
}

#[test]
#[ignore = "requires the pinned boundary fixtures documented in INTEGRATION.md"]
fn public_format_boundaries_are_refused() {
    let dir = std::env::var_os("WPSIO_FORMAT_BOUNDARY_SAMPLES")
        .expect("set WPSIO_FORMAT_BOUNDARY_SAMPLES to the verified fixtures directory");
    for line in include_str!("format_boundary_samples.tsv").lines() {
        let (name, _) = line.split_once('\t').unwrap();
        let path = Path::new(&dir).join(name);
        let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let result = WriterSource::from_bytes(&bytes);
        match name {
            "bug53475-password-is-pass.docx" => {
                assert!(matches!(result, Err(WpsError::Encrypted(_))), "{name}");
                assert!(matches!(identify(&bytes), Err(WpsError::Encrypted(_))), "{name}");
            }
            "password_tika_binaryrc4.doc" => {
                assert!(matches!(result, Err(WpsError::Encrypted(_))), "{name}");
            }
            "Word6_sections.doc" => {
                assert!(matches!(result, Err(WpsError::Unsupported(_))), "{name}");
            }
            _ => panic!("unclassified boundary fixture: {name}"),
        }
    }
}
