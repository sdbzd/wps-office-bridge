//! Probe a real .wps file: print the streams, the FIB, the records and the text.

use std::io::Write;

fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "G:/ai/wps-samples/newfile.wps".into());

    let mut out = std::io::stdout();
    let mut say = |line: String| writeln!(out, "{line}").ok();

    match wpsio::WpsDocument::open(&path) {
        Ok(doc) => {
            say(format!("file: {path}"));
            say(format!("streams: {}", doc.stream_names().join(", ")));
            say(format!("table stream: {}", doc.table_name));
            say(format!(
                "fib: wIdent={:#06X} nFib={:#06X} fcMin={} fcMac={} fcClx={} lcbClx={}",
                doc.fib.word_identifier,
                doc.fib.n_fib,
                doc.fib.fc_min,
                doc.fib.fc_mac,
                doc.fib.fc_clx,
                doc.fib.lcb_clx
            ));
            say(format!("blocks: {}", doc.block_count()));
            for (index, block) in doc.table.blocks().iter().enumerate() {
                say(format!(
                    "  [{index}] fc={:#X} lcb={}",
                    block.fc, block.lcb
                ));
            }
            say(format!("text: {:?}", doc.text));
        }
        Err(error) => {
            say(format!("error: {error}"));
        }
    }
}
