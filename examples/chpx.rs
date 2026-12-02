//! Print the character attributes of a `.wps` file.
//!
//! Unlike [`sprm8`], which walks the PAPX paragraphs, this walks the CHPX
//! runs through `PlcfBteChpx`, so the character-level properties are
//! visible: `sprmCHpsKern` (`0x484B`) and `sprmCHpsScale` (`0x4852`), which
//! the `sprm7_*` samples write.
//!
//! ```bash
//! cargo run --release --example chpx -- sprm7_spacing1.wps
//! ```

use std::io::Write;

use wpsio::sprm;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut out = std::io::stdout();
    for path in std::env::args().skip(1) {
        let doc = wpsio::WpsDocument::open(&path)?;
        let word_document = doc.container.require("WordDocument")?;
        let table = doc.container.require(&doc.table_name)?;
        // `fcPlcfbteChpx` is entry 12 of `rgFcLcb`, and that array lives in
        // the `WordDocument` stream, not the table stream.
        const FC_PLCF_BTE_CHPX: usize = 12;
        let at = doc.fib.rg_fc_lcb_offset + FC_PLCF_BTE_CHPX * 8;
        let fc = u32::from_le_bytes([
            word_document[at],
            word_document[at + 1],
            word_document[at + 2],
            word_document[at + 3],
        ]);
        let lcb = u32::from_le_bytes([
            word_document[at + 4],
            word_document[at + 5],
            word_document[at + 6],
            word_document[at + 7],
        ]);
        writeln!(out, "== {path}")?;
        writeln!(
            out,
            "  fcPlcfbteChpx=0x{fc:x} lcb=0x{lcb:x}"
        )?;
        if lcb == 0 {
            writeln!(out, "  no CHPX runs")?;
            continue;
        }
        let plc = table
            .get(fc as usize..fc as usize + lcb as usize)
            .ok_or("fcPlcfbteChpx outside the table stream")?;
        let entries = wpsio::fkp::parse_plcf_bte(plc)?;
        writeln!(out, "  entries={}", entries.len())?;
        for e in &entries {
            writeln!(out, "    entry pn={} fc=0x{:x}..0x{:x}", e.pn, e.fc_start, e.fc_end)?;
        }
        let mut index = 0usize;
        for entry in entries {
            let page = wpsio::fkp::fkp_page(word_document, entry.pn)?;
            let crun = page[511] as usize;
            let rgb_end = 4 * (crun + 1);
            let rgb: Vec<usize> = (0..crun).map(|i| page[rgb_end + i] as usize).collect();
            writeln!(
                out,
                "    page pn={} crun={} rgb_end={rgb_end} rgb={rgb:?} head={:02x?}",
                entry.pn,
                page[511],
                &page[..24]
            )?;
            for (i, &r) in rgb.iter().enumerate() {
                if r == 0 {
                    continue;
                }
                let from_end = 512 - r * 2;
                let from_arr = rgb_end + r * 2;
                writeln!(
                    out,
                    "    rgb[{i}]={r} from_end={from_end} bytes={:02x?} from_arr={from_arr} bytes={:02x?}",
                    page.get(from_end..from_end + 10).unwrap_or_default(),
                    page.get(from_arr..from_arr + 10).unwrap_or_default()
                )?;
            }
            let parsed = wpsio::fkp::parse_fkp_page(page)?;
            writeln!(out, "    parsed={}", parsed.len())?;
            // Diagnostic: the record the parser builds, with the offset it
            // was read from, so the `rgb` arithmetic can be checked against
            // the page.
            for (i, run) in parsed.iter().enumerate() {
                writeln!(
                    out,
                    "    run[{i}] fc=0x{:x}..0x{:x} cb={:02x} chpx={:02x?}",
                    run.fc_start,
                    run.fc_end,
                    run.chpx.first().copied().unwrap_or(0),
                    run.chpx
                )?;
            }
            for (i, &r) in rgb.iter().enumerate() {
                if r == 0 {
                    continue;
                }
                let at = 512 - r;
                writeln!(
                    out,
                    "    probe[{i}] rgb={r} at={at} page[at]={:02x} next={:02x?}",
                    page.get(at).copied().unwrap_or(0),
                    page.get(at + 1..at + 9).unwrap_or_default()
                )?;
            }
            // Print the whole page in 16-byte rows so the record can be
            // read off directly instead of inferred.
            for row in (0..512).step_by(16) {
                writeln!(
                    out,
                    "    {row:03x}: {:02x?}",
                    &page[row..row + 16]
                )?;
            }
            for run in parsed {
                writeln!(out, "    raw run chpx={:02x?}", run.chpx)?;
                let attrs = sprm::char_attributes(&run.chpx);
                if attrs.is_empty() {
                    continue;
                }
                writeln!(
                    out,
                    "    run {index} fc=0x{:x}..0x{:x} chpx={:02x?} {:?}",
                    run.fc_start,
                    run.fc_end,
                    run.chpx,
                    attrs
                )?;
                index += 1;
            }
        }
    }
    Ok(())
}
