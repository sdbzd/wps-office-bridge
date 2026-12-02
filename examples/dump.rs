//! Dump the FIB fields and the CLX of a .wps file for comparison.

use std::io::Write;

fn main() {
    let mut out = std::io::stdout();
    let mut say = |line: String| writeln!(out, "{line}").ok();

    for path in std::env::args().skip(1) {
        match wpsio::WpsDocument::open(&path) {
            Ok(doc) => {
                let wd = doc.container.require("WordDocument").unwrap_or_default();
                say(format!("== {path}"));
                say(format!("  wd len={} flags={:#06X}", wd.len(), doc.fib.flags));
                say(format!(
                    "  fcMin={} fcMac={} fcClx={} lcbClx={}",
                    doc.fib.fc_min, doc.fib.fc_mac, doc.fib.fc_clx, doc.fib.lcb_clx
                ));
                say(format!(
                    "  csw={} cslw={} cbRgFcLcb={} rgFcLcbOff={}",
                    doc.fib.csw,
                    doc.fib.cslw,
                    doc.fib.cb_rg_fc_lcb,
                    doc.fib.rg_fc_lcb_offset
                ));
                say(format!("  pieces={}", doc.clx.pieces.len()));
                for p in &doc.clx.pieces {
                    say(format!(
                        "    cp {}..{} fc={} comp={} blen={}",
                        p.cp_start,
                        p.cp_end,
                        p.fc,
                        p.compressed,
                        p.byte_len()
                    ));
                }
                say(format!("  text={:?}", doc.text));
            }
            Err(error) => {
                say(format!("== {path}: {error}"));
            }
        }
    }
}
