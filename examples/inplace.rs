//! In-place text replacement: same character count, no structural change.

use std::io::Write;

fn main() {
    let mut out = std::io::stdout();
    let mut say = |line: String| writeln!(out, "{line}").ok();

    let source = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "G:/ai/wps-samples/newfile.wps".into());
    let target = std::env::args()
        .nth(2)
        .unwrap_or_else(|| "G:/ai/wps-samples/inplace.wps".into());
    let text = std::env::args().nth(3).unwrap_or_else(|| "X".into());

    let mut doc = match wpsio::WpsDocument::open(&source) {
        Ok(doc) => doc,
        Err(error) => {
            say(format!("open failed: {error}"));
            return;
        }
    };
    say(format!("source text: {:?} (ccp={})", doc.text, doc.fib.ccp_text));

    if let Err(error) = doc.set_text_in_place(&text) {
        say(format!("set_text_in_place failed: {error}"));
        return;
    }
    if let Err(error) = doc.save(&target) {
        say(format!("save failed: {error}"));
        return;
    }
    say(format!("saved {target}"));
}
