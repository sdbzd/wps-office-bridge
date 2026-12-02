//! L3 check for `.et`: rewrite the Workbook stream in place and compare the
//! file byte for byte.
//!
//! ```bash
//! cargo run --release --example et_l3 -- rich.et out.et
//! ```

use std::io::Write;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut out = std::io::stdout();
    let mut say = |line: String| writeln!(out, "{line}").ok();

    let source = std::env::args().nth(1).unwrap_or_else(|| "G:/ai/wps-samples/rich.et".into());
    let target = std::env::args().nth(2).unwrap_or_else(|| "G:/ai/wps-samples/l3_et.et".into());

    let original = std::fs::read(&source)?;
    std::fs::copy(&source, &target)?;

    let workbook = wpsio::Workbook::from_bytes(&original)?;
    say(format!(
        "{}: {} bytes, {} records",
        source,
        original.len(),
        workbook.records.len()
    ));

    // No edit: the in-place writer must reproduce the original bytes.
    workbook.write_in_place(&target)?;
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
    Ok(())
}
