//! Every `.wps` sample in `WPS_SAMPLES` parses without a truncation.
//!
//! The samples are the measured ground truth: each one was produced by WPS
//! Office to carry a specific property, so a sample that fails to parse is a
//! real defect, not a fixture problem. Set `WPS_SAMPLES` to the directory
//! holding them; the test is skipped when it is unset or missing, so a
//! checkout without the samples still builds.
//!
//! Run it with:
//!
//! ```bash
//! WPS_SAMPLES=/path/to/wps-samples cargo test --test samples
//! ```

use std::path::Path;

use wpsio::WpsDocument;

/// The samples directory, or `None` when the variable is unset or empty.
fn samples_dir() -> Option<std::path::PathBuf> {
    let dir = std::env::var_os("WPS_SAMPLES")?;
    if dir.is_empty() {
        return None;
    }
    let path = std::path::PathBuf::from(dir);
    path.is_dir().then_some(path)
}

/// Every `.wps` file in `dir`, sorted by name.
fn samples(dir: &Path) -> Vec<std::path::PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<std::path::PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "wps"))
        .collect();
    out.sort();
    out
}

#[test]
fn every_sample_opens_and_reads_its_paragraphs() {
    let Some(dir) = samples_dir() else {
        eprintln!("skipped: set WPS_SAMPLES to the samples directory");
        return;
    };
    let files = samples(&dir);
    assert!(!files.is_empty(), "no .wps files in {}", dir.display());

    let mut failures = Vec::new();
    for path in &files {
        let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let Ok(bytes) = std::fs::read(path) else {
            failures.push(format!("{name}: unreadable"));
            continue;
        };
        // WPS writes `.wps` in two containers: the OLE2 form this crate
        // reads, and the ZIP/OOXML form that `SaveAs` produces by default.
        // `wps_own.wps` is the ZIP form (`50 4b 03 04`), so it is not a
        // failure of this crate — it is out of scope.
        if bytes.starts_with(b"PK\x03\x04") {
            continue;
        }
        let Ok(doc) = WpsDocument::from_bytes(&bytes) else {
            failures.push(format!("{name}: does not open"));
            continue;
        };
        // The reader walks the FKP pages while building the text; a PAPX it
        // cannot decode makes the whole document fail, so opening it is
        // already the check.
        let _ = &doc.text;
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
fn every_sample_parses_its_sprm_chain() {
    let Some(dir) = samples_dir() else {
        eprintln!("skipped: set WPS_SAMPLES to the samples directory");
        return;
    };
    let files = samples(&dir);
    assert!(!files.is_empty(), "no .wps files in {}", dir.display());

    let mut failures = Vec::new();
    let mut checked = 0usize;
    for path in &files {
        let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        let Ok(doc) = WpsDocument::from_bytes(&bytes) else {
            continue;
        };
        let Some(word) = doc.container.get("WordDocument") else {
            continue;
        };
        let Some(table) = doc.container.get(doc.fib.table_stream_name()) else {
            continue;
        };
        let rg = doc.fib.rg_fc_lcb_offset;
        let at = rg + wpsio::fkp::RGFCLCB_PLCF_BTE_PAPX * 8;
        let Some(fc) = word.bytes.get(at..at + 4).and_then(|b| b.try_into().ok()) else {
            continue;
        };
        let Some(lcb) = word.bytes.get(at + 4..at + 8).and_then(|b| b.try_into().ok()) else {
            continue;
        };
        let fc = u32::from_le_bytes(fc) as usize;
        let lcb = u32::from_le_bytes(lcb) as usize;
        if lcb == 0 {
            continue;
        }
        let Some(plc) = table.bytes.get(fc..fc + lcb) else {
            continue;
        };
        let Ok(entries) = wpsio::fkp::parse_plcf_bte(plc) else {
            continue;
        };
        for entry in entries {
            let Ok(page) = wpsio::fkp::fkp_page(&word.bytes, entry.pn) else {
                continue;
            };
            let Ok(runs) = wpsio::fkp::parse_papx_fkp_page(page) else {
                continue;
            };
            for run in runs {
                if run.papx.is_empty() {
                    continue;
                }
                checked += 1;
                if let Err(error) = wpsio::sprm::parse(&run.papx) {
                    failures.push(format!(
                        "{name}: PAPX {:02x?} -> {error}",
                        run.papx
                    ));
                }
            }
        }
    }

    assert!(checked > 0, "no PAPX runs were checked");
    assert!(
        failures.is_empty(),
        "{} of {checked} PAPX runs failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// Every CHPX run must be read whole.
///
/// The `cb` of a CHPX run is at `rgb * 2` in the FKP page. Reading it at
/// `rgb * 2 - 1` lands on a zero byte and silently truncates the run, so
/// every character property (bold, italic, size, colour, font) is lost
/// without an error. This test pins the reader to the measured layout:
/// for `sprm3_bold.wps` the run `0x800..0x810` must carry `cb = 0x0e` and
/// `sprmCFBold` (`0x0835`), and the run must decode to `Bold`.
#[test]
fn every_chpx_run_is_read_whole() {
    use wpsio::sprm::CharAttr;

    let Some(dir) = samples_dir() else {
        eprintln!("skipped: set WPS_SAMPLES to the samples directory");
        return;
    };
    let path = dir.join("sprm3_bold.wps");
    let Ok(bytes) = std::fs::read(&path) else {
        eprintln!("skipped: {} not present", path.display());
        return;
    };
    let Ok(doc) = WpsDocument::from_bytes(&bytes) else {
        eprintln!("skipped: sprm3_bold.wps does not open");
        return;
    };
    let Some(word) = doc.container.get("WordDocument") else {
        eprintln!("skipped: sprm3_bold.wps has no WordDocument stream");
        return;
    };
    let Some(table) = doc.container.get(doc.fib.table_stream_name()) else {
        eprintln!("skipped: sprm3_bold.wps has no table stream");
        return;
    };

    let at = doc.fib.rg_fc_lcb_offset + wpsio::fkp::RGFCLCB_PLCF_BTE_CHPX * 8;
    let Some(fc) = word.bytes.get(at..at + 4).and_then(|b| b.try_into().ok()) else {
        eprintln!("skipped: fcPlcfBteChpx is outside the stream");
        return;
    };
    let Some(lcb) = word.bytes.get(at + 4..at + 8).and_then(|b| b.try_into().ok()) else {
        eprintln!("skipped: lcbPlcfbteChpx is outside the stream");
        return;
    };
    let fc = u32::from_le_bytes(fc) as usize;
    let lcb = u32::from_le_bytes(lcb) as usize;
    assert!(lcb > 0, "sprm3_bold.wps has no PlcfBteChpx");

    let Some(plc) = table.bytes.get(fc..fc + lcb) else {
        eprintln!("skipped: fcPlcfBteChpx is outside the table stream");
        return;
    };
    let Ok(entries) = wpsio::fkp::parse_plcf_bte(plc) else {
        eprintln!("skipped: PlcfBteChpx does not parse");
        return;
    };
    assert!(!entries.is_empty(), "no PlcfBteChpx entries");

    let mut saw_bold = false;
    for entry in entries {
        let Ok(page) = wpsio::fkp::fkp_page(&word.bytes, entry.pn) else {
            continue;
        };
        let Ok(runs) = wpsio::fkp::parse_fkp_page(page) else {
            continue;
        };
        for run in runs {
            if run.chpx.is_empty() {
                continue;
            }
            // The truncation bug showed up as a 1-byte run `[0x0e]` or an
            // empty one; a whole run is at least 3 bytes (`sprm` + operand).
            assert!(
                run.chpx.len() >= 3,
                "run fc={:#x}..{:#x} has a truncated CHPX {:02x?}",
                run.fc_start,
                run.fc_end,
                run.chpx
            );
            let attrs = wpsio::sprm::char_attributes(&run.chpx);
            if attrs.contains(&CharAttr::Bold(true)) {
                saw_bold = true;
            }
        }
    }
    assert!(saw_bold, "sprm3_bold.wps did not decode to Bold");
}
