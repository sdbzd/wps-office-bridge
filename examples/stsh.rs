//! Print the style sheet of a `.wps` file.
//!
//! ```bash
//! cargo run --release --example stsh -- rich.wps
//! ```

use wpsio::WpsDocument;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: stsh <file.wps>");
        std::process::exit(2);
    };
    let doc = WpsDocument::open(&path)?;
    let container = doc.to_container();
    let table_name = doc.fib.table_stream_name();
    let table = container
        .get(table_name)
        .ok_or_else(|| format!("no {table_name} stream"))?;
    // The sheet is the `fcStshf..fcStshf+lcbStshf` slice of the table stream,
    // not the whole stream: `STD_START` is relative to the sheet.
    let fc = doc.fib.fc_stshf as usize;
    let lcb = doc.fib.lcb_stshf as usize;
    let sheet = table
        .bytes
        .get(fc..fc + lcb)
        .ok_or("fcStshf range outside the table stream")?;
    let sheet = wpsio::stsh::parse(sheet)?;

    println!(
        "{}: STSH {} bytes (fcStshf=0x{fc:x} lcbStshf=0x{lcb:x})",
        path, lcb
    );
    println!(
        "  cstd={} (a bound, not the count)  cbSTDBaseInFile={}  {} styles",
        sheet.cstd,
        sheet.cb_std_base_in_file,
        sheet.styles.len()
    );
    for style in &sheet.styles {
        let base = style
            .istd_base
            .map_or_else(|| "-".to_string(), |b| format!("0x{b:x}"));
        let upe = style
            .bch_upe
            .map_or_else(|| "-".to_string(), |b| format!("0x{b:x}"));
        println!(
            "  {:<24} @0x{:04x} cb=0x{:02x} istd={} istdBase={} bchUpe={} grupe={} sprms",
            style.name,
            style.offset,
            style.cb_std,
            style.istd,
            base,
            upe,
            style.grupe.len()
        );
    }
    Ok(())
}
