//! L3 check: rewrite a stream in place and compare the file byte-for-byte.

use std::io::Write;

fn main() {
    let mut out = std::io::stdout();
    let mut say = |line: String| writeln!(out, "{line}").ok();

    let source = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "G:/ai/wps-samples/wps_97.wps".into());
    let target = std::env::args()
        .nth(2)
        .unwrap_or_else(|| "G:/ai/wps-samples/l3.wps".into());

    let original = std::fs::read(&source).unwrap_or_default();
    std::fs::copy(&source, &target).ok();

    let doc = match wpsio::WpsDocument::open(&source) {
        Ok(doc) => doc,
        Err(error) => {
            say(format!("open failed: {error}"));
            return;
        }
    };

    // No edit: the in-place writer must reproduce the original bytes exactly.
    let mut doc = doc.clone();
    if let Err(error) = doc.set_text_in_place("Hello WPS") {
        say(format!("in-place failed: {error}"));
        return;
    }

    let container = doc.to_container();
    match container.write_in_place(&target) {
        Ok(()) => {
            let after = std::fs::read(&target).unwrap_or_default();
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
        Err(error) => {
            say(format!("write_in_place failed: {error}"));
        }
    }
}
