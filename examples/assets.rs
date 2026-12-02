//! Report the pictures and character runs of a `.wps` file.

use std::io::Write;

fn main() {
    let mut out = std::io::stdout();
    let mut say = |line: String| writeln!(out, "{line}").ok();

    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "G:/ai/wps-samples/rich.wps".into());
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("read {path}: {error}");
            return;
        }
    };

    let doc = match wpsio::WpsDocument::from_bytes(&bytes) {
        Ok(doc) => doc,
        Err(error) => {
            eprintln!("open: {error}");
            return;
        }
    };

    say(format!("text: {} units", doc.text.len()));
    say(format!("pictures: {}", doc.text.matches('\u{01}').count()));

    // Pictures: the Data stream.
    if let Some(data) = doc.container.get("Data") {
        match wpsio::pictures(&data.bytes) {
            Ok(pictures) => {
                say(format!("Data stream: {} bytes, {} picture(s)", data.bytes.len(), pictures.len()));
                for (index, picture) in pictures.iter().enumerate() {
                    say(format!(
                        "  [{index}] at {} kind={:?} bytes={}",
                        picture.offset,
                        picture.kind,
                        picture.bytes.len()
                    ));
                }
            }
            Err(error) => {
                say(format!("Data: {error}"));
            }
        }
    }

    // Character runs: the FKP pages.
    let word = match doc.container.require("WordDocument") {
        Ok(bytes) => bytes,
        Err(error) => {
            say(format!("WordDocument: {error}"));
            return;
        }
    };
    let table_name = doc.fib.table_stream_name();
    let table = doc.container.require(table_name).unwrap_or(&[]);
    let rg = doc.fib.rg_fc_lcb_offset;
    for (name, index) in [
        ("Chpx", wpsio::fkp::RGFCLCB_PLCF_BTE_CHPX),
        ("Papx", wpsio::fkp::RGFCLCB_PLCF_BTE_PAPX),
    ] {
        let at = rg + index * 8;
        let fc = u32::from_le_bytes(
            word.get(at..at + 4).unwrap_or(&[0; 4]).try_into().unwrap_or([0; 4]),
        ) as usize;
        let lcb = u32::from_le_bytes(
            word.get(at + 4..at + 8).unwrap_or(&[0; 4]).try_into().unwrap_or([0; 4]),
        ) as usize;
        if lcb == 0 {
            say(format!("PlcfBte{name}: empty"));
            continue;
        }
        let plc = match table.get(fc..fc + lcb) {
            Some(plc) => plc,
            None => {
                say(format!("PlcfBte{name}: out of range"));
                continue;
            }
        };
        let entries = match wpsio::fkp::parse_plcf_bte(plc) {
            Ok(entries) => entries,
            Err(error) => {
                say(format!("PlcfBte{name}: {error}"));
                continue;
            }
        };
        say(format!("PlcfBte{name}: {} entries", entries.len()));
        for entry in entries.iter().take(4) {
            let page = match wpsio::fkp::fkp_page(word, entry.pn) {
                Ok(page) => page,
                Err(error) => {
                    say(format!("  page {}: {error}", entry.pn));
                    continue;
                }
            };
            let runs = wpsio::fkp::parse_fkp_page(page).unwrap_or_default();
            say(format!(
                "  pn={} fc={}..{} runs={}",
                entry.pn,
                entry.fc_start,
                entry.fc_end,
                runs.len()
            ));
            for run in runs.iter().take(3) {
                say(format!(
                    "    fc={}..{} chpx={} bytes",
                    run.fc_start,
                    run.fc_end,
                    run.chpx.len()
                ));
            }
        }
    }
}
