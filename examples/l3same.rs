//! L3 check with a length-preserving edit.
//!
//! `set_text_in_place` requires the replacement to keep the same number of
//! UTF-16 units, so this example rewrites the first `n` units of the existing
//! text instead of replacing the whole document. It reports the resulting
//! byte diff so the caller can see that only the text region moved.

use std::io::Write;

fn main() {
    let mut out = std::io::stdout();
    let mut say = |line: String| writeln!(out, "{line}").ok();

    let source = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "G:/ai/wps-samples/complex.wps".into());
    let target = std::env::args()
        .nth(2)
        .unwrap_or_else(|| "G:/ai/wps-samples/l3same.wps".into());
    let marker = std::env::args()
        .nth(3)
        .unwrap_or_else(|| "WPSIO".into());

    let original = std::fs::read(&source).unwrap_or_default();
    // `write_in_place` rewrites an existing file, so the target has to be a
    // copy of the source before the call.
    std::fs::copy(&source, &target).ok();
    let mut doc = match wpsio::WpsDocument::open(&source) {
        Ok(doc) => doc,
        Err(error) => {
            say(format!("open failed: {error}"));
            return;
        }
    };

    let text = doc.text.clone();
    let units: Vec<u16> = text.encode_utf16().collect();
    say(format!(
        "text {} units, {} paragraphs",
        units.len(),
        text.matches('\r').count()
    ));

    // Replace the first `marker.len()` units with the marker, keeping the
    // total length so the piece table and FKP pages stay valid.
    let mut replacement: Vec<u16> = marker.encode_utf16().collect();
    if replacement.len() > units.len() {
        say("marker too long".into());
        return;
    }
    replacement.resize(units.len(), 0);
    replacement[..marker.len()].copy_from_slice(&marker.encode_utf16().collect::<Vec<_>>());
    for (index, unit) in units.iter().enumerate().skip(marker.len()) {
        replacement[index] = *unit;
    }
    let edited = String::from_utf16(&replacement).unwrap_or_else(|_| text.clone());

    if let Err(error) = doc.set_text_in_place(&edited) {
        say(format!("in-place failed: {error}"));
        return;
    }

    let container = doc.to_container();
    match container.write_in_place(&target) {
        Ok(()) => {
            let after = std::fs::read(&target).unwrap_or_default();
            let diffs: Vec<usize> = (0..original.len().min(after.len()))
                .filter(|&i| original[i] != after[i])
                .collect();
            say(format!(
                "L3: {} -> {} bytes, {} bytes differ, size {}",
                original.len(),
                after.len(),
                diffs.len(),
                if original.len() == after.len() {
                    "same"
                } else {
                    "CHANGED"
                }
            ));
            if let (Some(first), Some(last)) = (diffs.first(), diffs.last()) {
                say(format!("  diff range {first:#06X}..{last:#06X}"));
            }
        }
        Err(error) => {
            say(format!("write_in_place failed: {error}"));
        }
    }
}
