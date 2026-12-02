//! Print the paragraph properties of a `.wps` file.
//!
//! ```bash
//! cargo run --release --example sprm8 -- sprm8_indleft.wps
//! ```

use std::io::Write;

use wpsio::sprm;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut out = std::io::stdout();
    for path in std::env::args().skip(1) {
        let doc = wpsio::WpsDocument::open(&path)?;
        let word_document = doc.container.require("WordDocument")?;
        let table = doc.container.require(&doc.table_name)?;
        // `fcPlcfbtePapx` is entry 13 of `rgFcLcb`, and that array lives in
        // the `WordDocument` stream, not in the table stream.
        const FC_PLCF_BTE_PAPX: usize = 13;
        let at = doc.fib.rg_fc_lcb_offset + FC_PLCF_BTE_PAPX * 8;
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
        let plc = table
            .get(fc as usize..fc as usize + lcb as usize)
            .ok_or("fcPlcfbtePapx outside the table stream")?;
        let entries = wpsio::fkp::parse_plcf_bte(plc)?;
        writeln!(out, "== {path}")?;
        writeln!(
            out,
            "  probe: wd_len={} marker@0xDFA={:02x?} value@0xDFC={:02x?}",
            word_document.len(),
            word_document.get(0xDFA..0xDFC).unwrap_or_default(),
            word_document.get(0xDFC..0xDFE).unwrap_or_default()
        )?;
        writeln!(
            out,
            "  fcPlcfbtePapx=0x{fc:x} lcb=0x{lcb:x} entries={}",
            entries.len()
        )?;
        let mut index = 0usize;
        for entry in entries {
            let page = wpsio::fkp::fkp_page(word_document, entry.pn)?;
            writeln!(
                out,
                "  page pn={} fc=0x{:x}..0x{:x} crun={}",
                entry.pn,
                entry.fc_start,
                entry.fc_end,
                page[511]
            )?;
            for run in wpsio::fkp::parse_papx_fkp_page(page)? {
                let parsed = match sprm::parse(&run.papx) {
                    Ok(parsed) => parsed,
                    Err(error) => {
                        writeln!(out, "    run {index} papx={:02x?} ERR {error}", run.papx)?;
                        index += 1;
                        continue;
                    }
                };
                writeln!(
                    out,
                    "    sprms={:?}",
                    parsed
                        .iter()
                        .map(|s| (s.opcode, s.operand.clone()))
                        .collect::<Vec<_>>()
                )?;
                // Paragraph properties are not decoded into `CharAttr` yet:
                // `sprm_table` names the opcodes and the operand sizes, but
                // the mapping is still a design draft. The raw opcodes are
                // printed above; the `sprm_table` lookup annotates each one.
                let attrs: Vec<String> = parsed
                    .iter()
                    .filter_map(|s| wpsio::sprm_table::lookup(s.opcode))
                    .map(|p| p.name.to_string())
                    .collect();
                writeln!(
                    out,
                    "    run {index} istd={} papx={:02x?} {}",
                    run.istd,
                    run.papx,
                    attrs.join(" ")
                )?;
                index += 1;
            }
        }
    }
    Ok(())
}
