//! Round-trip test: read a .wps, set new text, write it, read it back.

use std::io::Write;

fn main() {
    let mut out = std::io::stdout();
    let mut say = |line: String| writeln!(out, "{line}").ok();

    let source = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "G:/ai/wps-samples/newfile.wps".into());
    let target = std::env::args()
        .nth(2)
        .unwrap_or_else(|| "G:/ai/wps-samples/roundtrip.wps".into());
    // Text may come from a file (--text-file <path>) so a shell cannot
    // mangle newlines, or from the third argument.
    let mut args = std::env::args().skip(3);
    let new_text = match args.next() {
        Some(flag) if flag == "--text-file" => {
            let path = args.next().unwrap_or_else(|| "text.txt".into());
            std::fs::read_to_string(path).unwrap_or_default()
        }
        Some(value) => value,
        None => "WPS 保真测试\r\n第二行 ABC 123".into(),
    };

    let mut doc = match wpsio::WpsDocument::open(&source) {
        Ok(doc) => doc,
        Err(error) => {
            say(format!("open failed: {error}"));
            return;
        }
    };
    say(format!("source text: {:?}", doc.text));
    say(format!("source streams: {}", doc.stream_names().join(", ")));

    if let Err(error) = doc.set_text(&new_text) {
        say(format!("set_text failed: {error}"));
        return;
    }
    if let Err(error) = doc.save(&target) {
        say(format!("save failed: {error}"));
        return;
    }

    match wpsio::WpsDocument::open(&target) {
        Ok(reopened) => {
            say(format!("reopened text: {:?}", reopened.text));
            // MS-DOC stores CR as the paragraph delimiter; compare on the
            // normalised form so the round trip is judged on content.
            let expected = {
                let mut normalized = new_text.replace("\r\n", "\r").replace('\n', "\r");
                if !normalized.ends_with('\r') {
                    normalized.push('\r');
                }
                normalized
            };
            say(format!(
                "fidelity: {}",
                if reopened.text == expected { "OK" } else { "MISMATCH" }
            ));
            say(format!(
                "streams: {}",
                reopened.stream_names().join(", ")
            ));
        }
        Err(error) => {
            say(format!("reopen failed: {error}"));
        }
    }
}
