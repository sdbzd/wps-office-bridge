use std::env;

fn main() {
    let args: Vec<String> = env::args().collect();
    let path = &args[1];
    let name = &args[2];
    let image = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("read {path}: {error}");
            return;
        }
    };

    const SECTOR: usize = 512;
    const FREESECT: u32 = 0xFFFF_FFFF;
    const ENDOFCHAIN: u32 = 0xFFFF_FFFE;

    let dir_start =
        u32::from_le_bytes([image[0x30], image[0x31], image[0x32], image[0x33]]) as usize;
    let mini_cutoff =
        u32::from_le_bytes([image[0x38], image[0x39], image[0x3A], image[0x3B]]) as usize;

    // DIFAT header: count + entries
    let fat_sector_count = u32::from_le_bytes([image[0x2C], image[0x2D], image[0x2E], image[0x2F]]);
    println!("image={} bytes", image.len());
    println!("dir_start={dir_start} fat_sectors={fat_sector_count} mini_cutoff={mini_cutoff}");

    let mut fat = Vec::new();
    for index in 0..109usize {
        let at = 0x4C + index * 4;
        let sector = u32::from_le_bytes([image[at], image[at + 1], image[at + 2], image[at + 3]]);
        if sector == FREESECT || sector == ENDOFCHAIN {
            continue;
        }
        let offset = 512 + sector as usize * SECTOR;
        println!("  DIFAT[{index}] sector={sector} offset=0x{offset:X}");
        for chunk in 0..SECTOR / 4 {
            let at = offset + chunk * 4;
            if at + 4 > image.len() {
                break;
            }
            fat.push(u32::from_le_bytes([
                image[at],
                image[at + 1],
                image[at + 2],
                image[at + 3],
            ]));
        }
    }
    println!("fat entries={}", fat.len());

    // Find the directory entry
    let mut sector = dir_start as u32;
    let mut guard = 0usize;
    while sector != ENDOFCHAIN && sector != FREESECT && guard < 1024 {
        let offset = 512 + sector as usize * SECTOR;
        if offset + SECTOR > image.len() {
            break;
        }
        for entry in 0..SECTOR / 128 {
            let at = offset + entry * 128;
            let name_len = u16::from_le_bytes([image[at + 0x40], image[at + 0x41]]) as usize;
            if name_len == 0 || name_len > 64 {
                continue;
            }
            let entry_type = image[at + 0x42];
            let raw = &image[at..at + name_len - 2];
            let units: Vec<u16> = raw
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .collect();
            let Ok(entry_name) = String::from_utf16(&units) else {
                continue;
            };
            let entry_start = u32::from_le_bytes([
                image[at + 0x74],
                image[at + 0x75],
                image[at + 0x76],
                image[at + 0x77],
            ]) as usize;
            let entry_size = u32::from_le_bytes([
                image[at + 0x78],
                image[at + 0x79],
                image[at + 0x7A],
                image[at + 0x7B],
            ]) as usize;
            if &entry_name == name {
                println!(
                    "FOUND {entry_name} type={entry_type} start={entry_start} size={entry_size} \
                     needed={}",
                    entry_size.div_ceil(SECTOR)
                );
                // Walk the chain without the needed cap
                let mut s = entry_start as u32;
                let mut chain = Vec::new();
                let mut g = 0usize;
                while s != ENDOFCHAIN && s != FREESECT && g < 4096 {
                    chain.push(s);
                    s = fat.get(s as usize).copied().unwrap_or(ENDOFCHAIN);
                    g += 1;
                }
                println!(
                    "chain len={} first={} last={}",
                    chain.len(),
                    chain.first().copied().unwrap_or(0),
                    chain.last().copied().unwrap_or(0)
                );
                println!("chain head={:?}", &chain[..chain.len().min(20)]);
                println!(
                    "chain tail={:?}",
                    &chain[chain.len().saturating_sub(10)..]
                );
            }
        }
        sector = fat.get(sector as usize).copied().unwrap_or(ENDOFCHAIN);
        guard += 1;
    }
}
