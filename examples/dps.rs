//! Print a `.dps` presentation's container and streams.
//!
//! ```bash
//! cargo run --release --example dps -- rich.dps
//! ```

use wpsio::Presentation;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: dps <file.dps>");
        std::process::exit(2);
    };
    let bytes = std::fs::read(&path)?;
    let presentation = Presentation::from_bytes(&bytes)?;

    println!(
        "{}: {} bytes, {:?} container",
        path,
        bytes.len(),
        presentation.container()
    );

    if let Some(ole2) = presentation.ole2() {
        println!("  OLE2 streams:");
        for stream in &ole2.streams {
            let storage = if stream.bytes.len() < 4096 { "mini" } else { "regular" };
            println!("    {:<32} {:>8} B  {}", stream.name, stream.bytes.len(), storage);
        }
    } else if let Some(zip) = presentation.zip() {
        let dirs = zip.entries.iter().filter(|e| e.directory).count();
        println!(
            "  ZIP: {} entries, {} directories",
            zip.entries.len(),
            dirs
        );
        for entry in zip.entries.iter().take(12) {
            println!(
                "    {:<48} {:>8} B{}",
                entry.name,
                entry.bytes.len(),
                if entry.directory { "  (dir)" } else { "" }
            );
        }
        if zip.entries.len() > 12 {
            println!("    ... {} more", zip.entries.len() - 12);
        }
    }
    Ok(())
}
