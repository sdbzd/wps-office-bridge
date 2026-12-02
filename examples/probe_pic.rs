fn main() {
    for path in std::env::args().skip(1) {
        let doc = match wpsio::WpsDocument::open(&path) { Ok(d) => d, Err(e) => { println!("{path}: {e}"); continue; } };
        let Some(data) = doc.container.get("Data") else { println!("{path}: NO Data stream"); continue; };
        println!("{path}: Data len={}", data.bytes.len());
        match wpsio::pictures(&data.bytes) {
            Ok(ps) => {
                println!("  pictures={}", ps.len());
                for p in &ps {
                    println!("    off={} kind={:?} len={} w={} h={} res={}x{}", p.offset, p.kind, p.bytes.len(), p.width_twips, p.height_twips, p.h_res, p.v_res);
                }
            }
            Err(e) => println!("  ERR {e}"),
        }
    }
}
