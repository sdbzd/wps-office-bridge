//! Print a `.et` workbook's records and verify a byte-level round trip.
//!
//! ```bash
//! cargo run --release --example et -- rich.et
//! ```

use wpsio::Workbook;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: et <file.et>");
        std::process::exit(2);
    };
    let bytes = std::fs::read(&path)?;
    let workbook = Workbook::from_bytes(&bytes)?;

    println!("{}: {} bytes", path, bytes.len());
    for stream in &workbook.container.streams {
        let storage = if stream.bytes.len() < 4096 { "mini" } else { "regular" };
        println!("  {:<32} {:>8} B  {}", stream.name, stream.bytes.len(), storage);
    }

    let stream = workbook
        .stream("Workbook")
        .ok_or("no Workbook stream")?;
    println!(
        "\n  Workbook {} bytes, {} records",
        stream.bytes.len(),
        workbook.records.len()
    );

    let mut counts: std::collections::BTreeMap<u16, usize> = std::collections::BTreeMap::new();
    for record in &workbook.records {
        *counts.entry(record.kind).or_default() += 1;
    }
    let mut ordered: Vec<(u16, usize)> = counts.into_iter().collect();
    ordered.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    for (kind, count) in ordered.iter().take(12) {
        println!("    0x{kind:04X} × {count}");
    }

    // Round-trip: the record stream must serialise back byte for byte.
    let rebuilt = wpsio::build_records(&workbook.records);
    println!(
        "\n  record stream: {} -> {} bytes, {}",
        stream.bytes.len(),
        rebuilt.len(),
        if rebuilt == stream.bytes { "IDENTICAL" } else { "DIFFERS" }
    );

    // The whole file must round-trip too.
    let out = workbook.to_bytes()?;
    let diff = bytes
        .iter()
        .zip(out.iter())
        .filter(|(a, b)| a != b)
        .count();
    println!(
        "  whole file: {} -> {} bytes, {} differing bytes",
        bytes.len(),
        out.len(),
        diff
    );
    Ok(())
}
