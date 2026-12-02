use std::env;

fn main() {
    let args: Vec<String> = env::args().collect();
    let path = &args[1];
    let image = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("read {path}: {error}");
            return;
        }
    };
    println!("image {} bytes", image.len());

    for name in [
        "WordDocument",
        "0Table",
        "1Table",
        "WpsCustomData",
        "SummaryInformation",
        "DocumentSummaryInformation",
        "Data",
    ] {
        match wpsio::container::locate_stream(&image, name) {
            Some(offsets) => {
                let mut written = 0usize;
                for (i, off) in offsets.iter().enumerate() {
                    let end = if i + 1 == offsets.len() {
                        (*off + 512).min(image.len())
                    } else {
                        *off + 512
                    };
                    written += end.saturating_sub(*off);
                }
                println!(
                    "stream {name} len={} offsets={} first=0x{:X} last=0x{:X} written={written}",
                    offsets.len(),
                    offsets.len(),
                    offsets.first().copied().unwrap_or(0),
                    offsets.last().copied().unwrap_or(0),
                );
            }
            None => println!("stream {name}: NOT LOCATED"),
        }
    }
}
