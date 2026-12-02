//! Report the font table of a `.wps` file.

use std::io::Write;

fn main() {
    let mut out = std::io::stdout();
    let mut say = |line: String| writeln!(out, "{line}").ok();

    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "G:/ai/wps-samples/sprm4_font.wps".into());
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("read {path}: {error}");
            return;
        }
    };
    let doc = match wpsio::WpsDocument::from_bytes(&bytes) {
        Ok(doc) => doc,
        Err(error) => {
            eprintln!("open: {error}");
            return;
        }
    };

    let table_name = doc.fib.table_stream_name();
    let Some(table) = doc.container.get(table_name) else {
        say(format!("no {table_name} stream"));
        return;
    };
    let Some(word) = doc.container.get("WordDocument") else {
        say("no WordDocument stream".into());
        return;
    };

    // rgFcLcb[0x0F] is fcSttbfFfn / lcbSttbfFfn.
    const STTBFFN: usize = 0x0F;
    let at = doc.fib.rg_fc_lcb_offset + STTBFFN * 8;
    let Some(fc) = word.bytes.get(at..at + 4).and_then(|b| b.try_into().ok()) else {
        say("no fcSttbfFfn".into());
        return;
    };
    let Some(lcb) = word.bytes.get(at + 4..at + 8).and_then(|b| b.try_into().ok()) else {
        say("no lcbSttbfFfn".into());
        return;
    };
    let fc = u32::from_le_bytes(fc) as usize;
    let lcb = u32::from_le_bytes(lcb) as usize;
    say(format!("SttbfFfn: fc=0x{fc:X} lcb={lcb}"));

    let Some(slice) = table.bytes.get(fc..fc + lcb) else {
        say("SttbfFfn out of range".into());
        return;
    };
    match wpsio::parse_fonts(slice) {
        Ok(fonts) => {
            say(format!("fonts: {}", fonts.len()));
            for font in &fonts {
                say(format!(
                    "  [{}] {:?} weight={} truetype={}",
                    font.index, font.name, font.weight, font.truetype
                ));
            }
        }
        Err(error) => {
            say(format!("parse: {error}"));
        }
    }
}
