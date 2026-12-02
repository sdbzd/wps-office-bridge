//! Diagnose `apply_in_place` step by step.

use std::io::Write;

fn main() {
    let mut out = std::io::stdout();
    let mut say = |line: String| writeln!(out, "{line}").ok();

    let source = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "G:/ai/wps-samples/wps_97.wps".into());
    let target = std::env::args()
        .nth(2)
        .unwrap_or_else(|| "G:/ai/wps-samples/l3_diag.wps".into());

    std::fs::copy(&source, &target).ok();
    let doc = match wpsio::WpsDocument::open(&source) {
        Ok(doc) => doc,
        Err(error) => {
            say(format!("open failed: {error}"));
            return;
        }
    };

    let image = std::fs::read(&target).unwrap_or_default();
    say(format!("image {} bytes", image.len()));

    for stream in &doc.container.streams {
        if stream.bytes.is_empty() {
            continue;
        }
        match wpsio::container::locate_stream(&image, &stream.name) {
            Some(offsets) => {
                say(format!(
                    "  {} -> {} offsets, first={:#X}",
                    stream.name,
                    offsets.len(),
                    offsets.first().copied().unwrap_or(0)
                ));
            }
            None => {
                say(format!("  {} -> NOT LOCATED", stream.name));
            }
        }
    }

    let container = doc.to_container();
    let mut copy = image.clone();
    match container.apply_in_place(&mut copy) {
        Ok(n) => {
            say(format!("apply_in_place OK: {n} bytes"));
        }
        Err(error) => {
            say(format!("apply_in_place FAILED: {error}"));
        }
    }

    // Compare against the container's own view of the streams.
    say(format!("container streams: {}", container.streams.len()));
    for stream in &container.streams {
        say(format!(
            "  container {} len={}",
            stream.name,
            stream.bytes.len()
        ));
    }
}
