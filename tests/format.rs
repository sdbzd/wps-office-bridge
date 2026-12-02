//! Every `.wps`, `.et` and `.dps` sample is identified by its content.
//!
//! The extension is not evidence: `.dps` is written both OLE2 and ZIP, so
//! the reader has to read the container and the payload. Set `WPS_SAMPLES`
//! to the directory holding the samples; the test is skipped when it is
//! unset or missing.

use std::path::Path;

use wpsio::format::{App, Container, Payload, identify};

fn samples_dir() -> Option<std::path::PathBuf> {
    let dir = std::env::var_os("WPS_SAMPLES")?;
    if dir.is_empty() {
        return None;
    }
    let path = std::path::PathBuf::from(dir);
    path.is_dir().then_some(path)
}

fn samples(dir: &Path, extensions: &[&str]) -> Vec<std::path::PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<std::path::PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| extensions.contains(&ext))
        })
        .collect();
    out.sort();
    out
}

#[test]
fn every_writer_sample_is_identified() {
    let Some(dir) = samples_dir() else {
        eprintln!("skipped: set WPS_SAMPLES to the samples directory");
        return;
    };
    let files = samples(&dir, &["wps"]);
    assert!(!files.is_empty(), "no .wps files in {}", dir.display());

    let mut failures = Vec::new();
    let mut ole2 = 0usize;
    let mut zip = 0usize;
    for path in &files {
        let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let Ok(bytes) = std::fs::read(path) else {
            failures.push(format!("{name}: unreadable"));
            continue;
        };
        match identify(&bytes) {
            Ok(format) => {
                if format.app != App::Writer {
                    failures.push(format!("{name}: {format:?}"));
                    continue;
                }
                // `.wps` is written two ways: OLE2 (MS-DOC) and ZIP (OOXML,
                // `wps_own.wps` is the latter). Both are Writer documents.
                match format.container {
                    Container::Ole2 => {
                        ole2 += 1;
                        if format.payload != Payload::MsDoc {
                            failures.push(format!("{name}: OLE2 but {format:?}"));
                        }
                    }
                    Container::Zip => {
                        zip += 1;
                        if format.payload != Payload::Ooxml {
                            failures.push(format!("{name}: ZIP but {format:?}"));
                        }
                    }
                }
            }
            Err(error) => failures.push(format!("{name}: {error}")),
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} samples failed:\n{}",
        failures.len(),
        files.len(),
        failures.join("\n")
    );
    assert!(ole2 > 0, "no OLE2 `.wps` sample");
    assert!(zip > 0, "no ZIP `.wps` sample");
}

#[test]
fn every_spreadsheet_sample_is_identified() {
    let Some(dir) = samples_dir() else {
        eprintln!("skipped: set WPS_SAMPLES to the samples directory");
        return;
    };
    let files = samples(&dir, &["et"]);
    assert!(!files.is_empty(), "no .et files in {}", dir.display());

    let mut failures = Vec::new();
    for path in &files {
        let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let Ok(bytes) = std::fs::read(path) else {
            failures.push(format!("{name}: unreadable"));
            continue;
        };
        match identify(&bytes) {
            Ok(format) => {
                if format.app != App::Spreadsheets || format.payload != Payload::MsXls {
                    failures.push(format!("{name}: {format:?}"));
                }
            }
            Err(error) => failures.push(format!("{name}: {error}")),
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} samples failed:\n{}",
        failures.len(),
        files.len(),
        failures.join("\n")
    );
}

#[test]
fn every_presentation_sample_is_identified() {
    let Some(dir) = samples_dir() else {
        eprintln!("skipped: set WPS_SAMPLES to the samples directory");
        return;
    };
    let files = samples(&dir, &["dps"]);
    assert!(!files.is_empty(), "no .dps files in {}", dir.display());

    let mut failures = Vec::new();
    let mut ole2 = 0usize;
    let mut zip = 0usize;
    for path in &files {
        let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let Ok(bytes) = std::fs::read(path) else {
            failures.push(format!("{name}: unreadable"));
            continue;
        };
        match identify(&bytes) {
            Ok(format) => {
                if format.app != App::Presentation {
                    failures.push(format!("{name}: {format:?}"));
                    continue;
                }
                match format.container {
                    Container::Ole2 => {
                        ole2 += 1;
                        if format.payload != Payload::MsPpt {
                            failures.push(format!("{name}: OLE2 but {format:?}"));
                        }
                    }
                    Container::Zip => {
                        zip += 1;
                        if format.payload != Payload::Ooxml {
                            failures.push(format!("{name}: ZIP but {format:?}"));
                        }
                    }
                }
            }
            Err(error) => failures.push(format!("{name}: {error}")),
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} samples failed:\n{}",
        failures.len(),
        files.len(),
        failures.join("\n")
    );
    // Both forms must be present: the `.dps` extension is written two ways,
    // so a test that only sees one is not exercising the reader.
    assert!(ole2 > 0, "no OLE2 `.dps` sample");
    assert!(zip > 0, "no ZIP `.dps` sample");
}
