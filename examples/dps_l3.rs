//! L3 check for `.dps`: write the OLE2 form in place and compare the file
//! byte for byte.
//!
//! ```bash
//! cargo run --release --example dps_l3 -- newfile.dps out.dps
//! ```

use std::io::Write;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut out = std::io::stdout();
    let mut say = |line: String| writeln!(out, "{line}").ok();

    let source = std::env::args().nth(1).unwrap_or_else(|| "G:/ai/wps-samples/newfile.dps".into());
    let target = std::env::args().nth(2).unwrap_or_else(|| "G:/ai/wps-samples/_l3_dps.dps".into());

    let original = std::fs::read(&source)?;
    std::fs::copy(&source, &target)?;

    let presentation = wpsio::Presentation::from_bytes(&original)?;
    say(format!(
        "{}: {} bytes, {:?} container",
        source,
        original.len(),
        presentation.container()
    ));

    let result = match &presentation {
        wpsio::Presentation::Ole2(_) => presentation.write_in_place(&target),
        wpsio::Presentation::Zip(zip) => {
            let rebuilt = zip.to_bytes();
            std::fs::write(&target, &rebuilt)?;
            // The rebuilt archive must read back to the same entries.
            let reread = wpsio::Zip::from_bytes(&rebuilt)?;
            let same_entries = reread.entries == zip.entries;
            say(format!(
                "  ZIP rebuild: {} -> {} bytes, {} entries, {}",
                original.len(),
                rebuilt.len(),
                zip.entries.len(),
                if same_entries { "entries IDENTICAL" } else { "entries DIFFER" }
            ));
            Ok(())
        }
    };

    match result {
        Ok(()) => {
            let after = std::fs::read(&target)?;
            let same = original == after;
            say(format!(
                "L3: {} ({} -> {} bytes)",
                if same { "IDENTICAL" } else { "DIFFERS" },
                original.len(),
                after.len()
            ));
            if !same {
                let diffs: Vec<usize> = (0..original.len().min(after.len()))
                    .filter(|&i| original[i] != after[i])
                    .collect();
                say(format!("differing bytes: {}", diffs.len()));
                for offset in diffs.iter().take(12) {
                    say(format!(
                        "  {offset:#06X}: {:#04X} -> {:#04X}",
                        original[*offset], after[*offset]
                    ));
                }
            }
        }
        Err(e) => {
            say(format!("write failed: {e}"));
        }
    }
    Ok(())
}
