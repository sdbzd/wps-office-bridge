//! Dump the table attributes a PAPX resolves to.
//!
//! ```text
//! cargo run --release --example tableattr -- <file.wps>
//! ```

use wpsio::fkp::{parse_papx_fkp_page, parse_plcf_bte};
use wpsio::sprm::{paragraph_attributes, ParaAttr};
use wpsio::WpsDocument;

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: tableattr <file.wps>");
        return;
    };
    let Ok(container) = wpsio::container::Container::open(&path) else {
        eprintln!("cannot open {path}");
        return;
    };
    let Ok(doc) = WpsDocument::open(&path) else {
        eprintln!("cannot parse {path}");
        return;
    };
    let Some(word) = container.require("WordDocument").ok() else {
        eprintln!("no WordDocument");
        return;
    };
    let Some(table) = container.require(doc.fib.table_stream_name()).ok() else {
        eprintln!("no table stream");
        return;
    };
    println!("== {path}");
    let rg = doc.fib.rg_fc_lcb_offset;
    let at = rg + 13 * 8; // rgFcLcb[13] = PlcfBtePapx
    let fc = u32::from_le_bytes(word[at..at + 4].try_into().unwrap_or([0; 4])) as usize;
    let lcb = u32::from_le_bytes(word[at + 4..at + 8].try_into().unwrap_or([0; 4])) as usize;
    let Some(plc) = table.get(fc..fc + lcb) else {
        eprintln!("PlcfBtePapx out of range");
        return;
    };
    let Ok(entries) = parse_plcf_bte(plc) else {
        eprintln!("PlcfBtePapx parse failed");
        return;
    };
    for entry in entries {
        let pn = entry.pn as usize;
        let Some(page) = word.get(pn * 512..pn * 512 + 512) else {
            continue;
        };
        let Ok(runs) = parse_papx_fkp_page(page) else {
            continue;
        };
        for run in runs {
            let attrs = paragraph_attributes(&run.papx);
            let found: Vec<_> = attrs
                .iter()
                .filter(|a| {
                    matches!(
                        a,
                        ParaAttr::TableBorders(_)
                            | ParaAttr::TableShading { .. }
                            | ParaAttr::TableShadingColor(_)
                    )
                })
                .collect();
            if !found.is_empty() {
                println!("  pn={pn} fc={}..{} istd={}", run.fc_start, run.fc_end, run.istd);
                for attr in found {
                    println!("    {attr:?}");
                }
            }
        }
    }
}
