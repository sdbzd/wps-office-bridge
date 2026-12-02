//! Dump the field list and the extracted field text from a `.wps` file.
//!
//! ```text
//! cargo run --release --example fldprobe -- <file.wps>
//! ```

use wpsio::fld::{extract_fields, parse_fields};
use wpsio::WpsDocument;

/// `rgFcLcb[16]` is `fcPlcffldMom` / `lcbPlcffldMom`.
const PLCF_FLD_MOM: usize = 16;

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: fldprobe <file.wps>");
        return;
    };
    let Ok(container) = wpsio::container::Container::open(&path) else {
        eprintln!("cannot read {path}");
        return;
    };
    let Ok(doc) = WpsDocument::open(&path) else {
        eprintln!("cannot open {path}");
        return;
    };
    let table_name = doc.fib.table_stream_name();
    let Some(table) = container.require(table_name).ok() else {
        eprintln!("no table stream");
        return;
    };
    // `rgFcLcb` lives in the `WordDocument` stream, not in the table stream.
    let Some(word) = container.require("WordDocument").ok() else {
        eprintln!("no WordDocument");
        return;
    };
    let rg = doc.fib.rg_fc_lcb_offset;
    let at = rg + PLCF_FLD_MOM * 8;
    let fc = u32::from_le_bytes(word[at..at + 4].try_into().unwrap_or([0; 4]));
    let lcb = u32::from_le_bytes(word[at + 4..at + 8].try_into().unwrap_or([0; 4]));
    println!("PlcfFld fc={fc} lcb={lcb}");
    let Some(plc) = table.get(fc as usize..fc as usize + lcb as usize) else {
        eprintln!("PlcfFld out of range");
        return;
    };
    match parse_fields(plc) {
        Ok(fields) => {
            println!("FLD entries: {}", fields.len());
            for (i, f) in fields.iter().enumerate() {
                println!(
                    "  [{i}] ch={:#04x} flags={:#04x} data={:02x?}",
                    f.ch, f.flags, f.data
                );
            }
        }
        Err(e) => println!("parse_fields: {e}"),
    }
    let text = doc.text.clone();
    let extracted = extract_fields(&text);
    println!("fields in text: {}", extracted.len());
    for (i, f) in extracted.iter().enumerate() {
        println!(
            "  [{i}] cp={} instr={:?} result={:?}",
            f.cp, f.instruction, f.result
        );
    }
}
