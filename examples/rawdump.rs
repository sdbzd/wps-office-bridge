//! Dump the raw bytes of `STSH` records.
//!
//! ```bash
//! cargo run --release --example rawdump -- complex2.wps
//! ```

use wpsio::WpsDocument;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let Some(path) = std::env::args().nth(1) else {
        return Err("usage: rawdump <file.wps>".into());
    };
    let doc = WpsDocument::open(&path)?;
    let container = doc.to_container();
    let tname = doc.fib.table_stream_name();
    let table = container.get(tname).ok_or("no table stream")?;
    let fc = doc.fib.fc_stshf as usize;
    let lcb = doc.fib.lcb_stshf as usize;
    let sheet = &table.bytes[fc..fc + lcb];
    println!("{path}: sheet {lcb} bytes");

    let sheet = wpsio::stsh::parse(sheet)?;
    for style in &sheet.styles {
        let at = style.offset;
        println!(
            "--- {} @0x{at:04x} cb=0x{:02x} istd={} istdBase={:?} bchUpe={:?} ---",
            style.name, style.cb_std, style.istd, style.istd_base, style.bch_upe
        );
        let end = (at + style.cb_std as usize).min(table.bytes.len());
        let mut row = at;
        while row < end {
            let mut hex = String::new();
            let mut txt = String::new();
            for i in 0..16 {
                let Some(byte) = table.bytes.get(fc + row + i) else { break };
                hex.push_str(&format!("{byte:02x} "));
                txt.push(if byte.is_ascii_graphic() { *byte as char } else { '.' });
            }
            println!("  {row:04x}: {hex} {txt}");
            row += 16;
        }
    }
    Ok(())
}
