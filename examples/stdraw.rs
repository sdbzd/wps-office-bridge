//! Dump the raw bytes of each `STD` record.
//!
//! ```text
//! cargo run --release --example stdraw -- <file.wps>
//! ```

use wpsio::WpsDocument;

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: stdraw <file.wps>");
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
    let at = doc.fib.rg_fc_lcb_offset;
    let fc = u32::from_le_bytes(word[at..at + 4].try_into().unwrap_or([0; 4])) as usize;
    let lcb = u32::from_le_bytes(word[at + 4..at + 8].try_into().unwrap_or([0; 4])) as usize;
    let Some(slice) = table.get(fc..fc + lcb) else {
        eprintln!("STSH out of range");
        return;
    };
    // `STSHI` is `0x12` bytes; the first `STD` is at `0x430` from the slice.
    let mut at = 0x430;
    // Dump the raw bytes at the start so the layout can be checked against
    // the parser's assumptions.
    let head: Vec<String> = slice[at..(at + 32).min(slice.len())]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    println!("raw @0x{at:04x}: {}", head.join(" "));
    while at + 4 <= slice.len() {
        let cb = u16::from_le_bytes([slice[at], slice[at + 1]]) as usize;
        if cb == 0 || at + cb > slice.len() {
            break;
        }
        let rec = &slice[at..at + cb];
        if rec.len() < 4 {
            at += cb;
            continue;
        }
        // `STD` layout: `cbStd`(2) `cch`(2, UTF-16 units) `name`(cch*2)
        // `tail`. A record whose `cch` is huge is not a style; stop rather
        // than walk off the end.
        // `STD` layout: `cbStd`(0x00) `stdfBase`(0x02) `stdf`(0x04)
        // `cch`(0x0c) `name`(0x0e) `xstz terminator` `istd` `bchUpe` `grupe`.
        let cch = u16::from_le_bytes([rec[0x0c], rec[0x0d]]) as usize;
        if cch > 128 {
            println!("@0x{at:04x} cb={cb} cch={cch} (not a style)");
            break;
        }
        let name_end = 0x0e + cch * 2;
        let name = if cch == 0 || name_end > rec.len() {
            String::new()
        } else {
            String::from_utf16_lossy(&rec[0x0e..name_end]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| u16::from_le_bytes([p[0], p[1]]))
                .collect::<Vec<_>>())
        };
        println!("@0x{at:04x} cb={cb} cch={cch} name={name:?}");
        // The tail after the name, up to the first 24 bytes.
        let tail_end = (name_end + 24).min(rec.len());
        if name_end <= rec.len() && name_end <= tail_end {
            let tail: Vec<String> = rec[name_end..tail_end]
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            println!("   tail: {}", tail.join(" "));
        }
        at += cb;
    }
}
