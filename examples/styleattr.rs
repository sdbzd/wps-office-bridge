//! Dump each style's paragraph and character attributes.
//!
//! ```text
//! cargo run --release --example styleattr -- <file.wps>
//! ```

use wpsio::stsh;
use wpsio::WpsDocument;

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: styleattr <file.wps>");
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
    // `rgFcLcb[0]` is `fcStshf` / `lcbStshf`.
    let at = doc.fib.rg_fc_lcb_offset;
    let fc = u32::from_le_bytes(word[at..at + 4].try_into().unwrap_or([0; 4])) as usize;
    let lcb = u32::from_le_bytes(word[at + 4..at + 8].try_into().unwrap_or([0; 4])) as usize;
    let Some(slice) = table.get(fc..fc + lcb) else {
        eprintln!("STSH out of range");
        return;
    };
    let Ok(sheet) = stsh::parse(slice) else {
        eprintln!("STSH parse failed");
        return;
    };
    println!("== {path}: {} styles", sheet.styles.len());
    for style in &sheet.styles {
        let para: Vec<_> = style
            .grupe
            .iter()
            .filter_map(wpsio::Sprm::paragraph_attribute)
            .collect();
        let chr: Vec<_> = style
            .grupe
            .iter()
            .filter_map(wpsio::Sprm::attribute)
            .collect();
        println!(
            "  {:<24} istd={:<3} para={} chr={}",
            style.name,
            style.istd,
            para.len(),
            chr.len()
        );
        if std::env::var("RAW").is_ok() {
            for sprm in &style.grupe {
                println!("      raw {:#06x} {:02x?}", sprm.opcode, sprm.operand);
            }
        }
        for p in &para {
            println!("      {p:?}");
        }
    }
}
