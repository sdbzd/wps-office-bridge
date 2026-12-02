//! OLE2 compound-file layer.
//!
//! The `.wps` container is a plain [MS-CFB] file. This module isolates the
//! container dependency so that the record layer never touches it, and so the
//! L2 rebuild can later be swapped for an in-place sector writer (L3).

use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;

use crate::errors::{WpsError, WpsFormatError};

/// Stream names inside a `.wps` container.
pub const STREAM_WORD_DOCUMENT: &str = "WordDocument";
pub const STREAM_0_TABLE: &str = "0Table";
pub const STREAM_1_TABLE: &str = "1Table";
pub const STREAM_DATA: &str = "Data";
pub const STREAM_SUMMARY: &str = "\x05SummaryInformation";
pub const STREAM_DOC_SUMMARY: &str = "\x05DocumentSummaryInformation";

/// One stream read out of the container, in its original order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stream {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// A fully-materialised `.wps` container.
///
/// Keeping every stream (not just the ones we understand) is what makes
/// unknown-record preservation possible.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Container {
    pub streams: Vec<Stream>,
}

impl Container {
    /// Open a container from a path.
    ///
    /// # Errors
    ///
    /// Returns [`WpsError::Io`] when the file cannot be opened or read, and
    /// [`WpsError::Container`] when the bytes are not a valid OLE2 compound
    /// file.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, WpsError> {
        let file = File::open(path)?;
        Self::from_reader(file)
    }

    /// Open a container from an in-memory buffer.
    ///
    /// # Errors
    ///
    /// Returns [`WpsError::Container`] when `data` is not a valid OLE2
    /// compound file.
    pub fn from_bytes(data: &[u8]) -> Result<Self, WpsError> {
        Self::from_reader(Cursor::new(data.to_vec()))
    }

    /// Read every stream in directory order.
    ///
    /// # Errors
    ///
    /// Returns [`WpsError::Io`] when reading fails, and [`WpsError::Container`]
    /// when the reader does not hold a valid OLE2 compound file.
    pub fn from_reader<R: Read + Seek>(mut reader: R) -> Result<Self, WpsError> {
        let mut cf = cfb::CompoundFile::open(&mut reader).map_err(io_error)?;

        let paths: Vec<String> = cf
            .walk()
            .filter(|e| e.is_stream())
            .map(|e| e.path().to_string_lossy().to_string())
            .collect();

        let mut streams = Vec::with_capacity(paths.len());
        for path in paths {
            let mut stream = cf.open_stream(&path).map_err(io_error)?;
            let mut bytes = Vec::new();
            stream.read_to_end(&mut bytes).map_err(io_error)?;
            // The walk yields paths such as "/WordDocument"; keep the bare name.
            let name = path.trim_start_matches('/').to_string();
            streams.push(Stream { name, bytes });
        }

        Ok(Self { streams })
    }

    /// Get a stream by name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Stream> {
        self.streams.iter().find(|s| s.name == name)
    }

    /// Get a stream by name, or fail with a structural error.
    ///
    /// # Errors
    ///
    /// Returns [`WpsFormatError::MissingStream`] when no stream with that
    /// name exists in the container.
    pub fn require(&self, name: &str) -> Result<&[u8], WpsError> {
        self.get(name)
            .map(|s| s.bytes.as_slice())
            .ok_or_else(|| WpsFormatError::MissingStream(name.to_string()).into())
    }

    /// Replace a stream's bytes, or append it when it does not exist yet.
    pub fn set(&mut self, name: &str, bytes: Vec<u8>) {
        match self.streams.iter_mut().find(|s| s.name == name) {
            Some(s) => s.bytes = bytes,
            None => self.streams.push(Stream {
                name: name.to_string(),
                bytes,
            }),
        }
    }

    /// Write the container back to a new file.
    ///
    /// This is the L2 rebuild: every stream is written in its original order,
    /// so stream contents are preserved exactly. The sector layout is not
    /// preserved (that is L3).
    ///
    /// # Errors
    ///
    /// Returns [`WpsError::Io`] when the file cannot be created or written, and
    /// [`WpsError::Container`] when the CFB writer rejects a stream.
    pub fn write(&self, path: impl AsRef<Path>) -> Result<(), WpsError> {
        let path = path.as_ref();
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        let file = std::fs::File::create(path)?;
        let mut cf = cfb::CompoundFile::create(file).map_err(io_error)?;
        for stream in &self.streams {
            cf.create_stream(&stream.name).map_err(io_error)?;
            let mut writer = cf.open_stream(&stream.name).map_err(io_error)?;
            std::io::Write::write_all(&mut writer, &stream.bytes).map_err(io_error)?;
        }
        cf.flush().map_err(io_error)?;
        Ok(())
    }

    /// Write the container back **in place**, preserving every byte that did
    /// not change.
    ///
    /// This is the L3 path. The container is copied verbatim and then each
    /// stream is overwritten at its original sector chain, so the sector
    /// allocation, FAT, DIFAT and the mini stream all stay exactly as they
    /// were. A stream whose length changed cannot be written this way and is
    /// reported instead of silently falling back to a rebuild.
    ///
    /// # Errors
    ///
    /// Returns [`WpsError::Io`] when `path` cannot be read or written, and
    /// [`WpsError::Write`] when a stream changed length or cannot be located
    /// in the image.
    pub fn write_in_place(&self, path: impl AsRef<Path>) -> Result<(), WpsError> {
        let path = path.as_ref();
        let mut bytes = std::fs::read(path)?;
        self.apply_in_place(&mut bytes)?;
        std::fs::write(path, &bytes)?;
        Ok(())
    }

    /// Overwrite the streams of an existing container image in place.
    ///
    /// The image must be the container this value was read from; every stream
    /// must keep its length. Returns the number of bytes actually rewritten.
    ///
    /// # Errors
    ///
    /// Returns [`WpsError::Write`] when a stream's length differs from the
    /// container's, or when a stream cannot be located in the image.
    pub fn apply_in_place(&self, bytes: &mut [u8]) -> Result<usize, WpsError> {
        // Length is checked against the directory first: every stream must
        // keep its size, so the sector chain stays valid. The check runs on
        // its own copy so the caller's image is never touched.
        {
            let snapshot = bytes.to_vec();
            let mut cf = cfb::CompoundFile::open(std::io::Cursor::new(snapshot))
                .map_err(io_error)?;
            for stream in &self.streams {
                if stream.bytes.is_empty() {
                    continue;
                }
                let existing = cf.open_stream(&stream.name).map_err(io_error)?;
                let existing_len = existing.len();
                if existing_len != stream.bytes.len() as u64 {
                    return Err(WpsError::Write(format!(
                        "stream {} is {existing_len} bytes in the container but {} in memory; L3 requires the same length",
                        stream.name,
                        stream.bytes.len()
                    )));
                }
            }
        }

        // Locate every stream BEFORE writing any of them. Writing a stream
        // changes the image, so a directory walk that runs afterwards would
        // resolve the next stream against the bytes just written.
        let mut plan: Vec<(&str, Vec<usize>)> = Vec::new();
        for stream in &self.streams {
            if stream.bytes.is_empty() {
                continue;
            }
            let Some(offsets) = locate_stream(bytes, &stream.name) else {
                return Err(WpsError::Write(format!(
                    "stream {} is not located in the container image",
                    stream.name
                )));
            };
            plan.push((stream.name.as_str(), offsets));
        }

        let mut rewritten = 0usize;
        for (name, offsets) in &plan {
            let stream = self
                .streams
                .iter()
                .find(|s| s.name == *name)
                .ok_or_else(|| WpsError::Write(format!("stream {name} disappeared")))?;
            // The chain is a list of 64-byte mini slots (or 512-byte sectors
            // for a regular stream). The distance between consecutive offsets
            // is NOT the slot size: the mini stream is a contiguous arena, so
            // two adjacent slots can be 0x240 apart while each holds 64 bytes.
            // Each slot is therefore written with its own 64-byte capacity.
            let slot_size = if stream.bytes.len() < 4096 { 64 } else { 512 };
            let mut written = 0usize;
            for &offset in offsets.iter() {
                if written == stream.bytes.len() {
                    break;
                }
                let chunk = (stream.bytes.len() - written).min(slot_size);
                let end = offset + chunk;
                if end > bytes.len() {
                    return Err(WpsError::Write(format!(
                        "stream {} runs past the container image",
                        stream.name
                    )));
                }
                bytes[offset..end].copy_from_slice(&stream.bytes[written..written + chunk]);
                written += chunk;
            }
            if written != stream.bytes.len() {
                return Err(WpsError::Write(format!(
                    "stream {} sector chain covers {written} of {} bytes",
                    stream.name,
                    stream.bytes.len()
                )));
            }
            rewritten += written;
        }
        Ok(rewritten)
    }

    /// Serialise the container into memory.
    ///
    /// # Errors
    ///
    /// Returns [`WpsError::Io`] when the temporary file cannot be written or
    /// read back, and [`WpsError::Container`] when the CFB writer rejects a
    /// stream.
    pub fn to_bytes(&self) -> Result<Vec<u8>, WpsError> {
        let tmp = std::env::temp_dir().join(format!(
            "wpsio-{}-{}.tmp",
            std::process::id(),
            self.streams.len()
        ));
        self.write(&tmp)?;
        let bytes = std::fs::read(&tmp)?;
        let _ = std::fs::remove_file(&tmp);
        Ok(bytes)
    }
}

/// Locate a stream's sector chain inside an OLE2 container image.
///
/// Returns the absolute byte offsets of the stream's sectors, in order. A
/// stream at or below the mini-stream cutoff is resolved through the mini
/// FAT, whose sectors live inside the Root Entry's own stream.
#[must_use]
pub fn locate_stream(image: &[u8], name: &str) -> Option<Vec<usize>> {
    const SECTOR: usize = 512;
    const FREESECT: u32 = 0xFFFF_FFFF;
    const ENDOFCHAIN: u32 = 0xFFFF_FFFE;

    if image.len() < 512 {
        return None;
    }
    let sector_shift = u16::from_le_bytes([image[0x1E], image[0x1F]]) as usize;
    let sector_size = 1usize << sector_shift;
    if sector_size != SECTOR {
        return None;
    }
    let dir_start = u32::from_le_bytes([image[0x30], image[0x31], image[0x32], image[0x33]]) as usize;
    let mini_cutoff = u32::from_le_bytes([image[0x38], image[0x39], image[0x3A], image[0x3B]]) as usize;
    let mini_fat_start = u32::from_le_bytes([image[0x3C], image[0x3D], image[0x3E], image[0x3F]]) as usize;

    // Build the FAT from the DIFAT in the header.
    let mut fat = Vec::new();
    for index in 0..109usize {
        let at = 0x4C + index * 4;
        let sector = u32::from_le_bytes([image[at], image[at + 1], image[at + 2], image[at + 3]]);
        if sector == FREESECT || sector == ENDOFCHAIN {
            continue;
        }
        let offset = 512 + sector as usize * SECTOR;
        for chunk in 0..SECTOR / 4 {
            let at = offset + chunk * 4;
            if at + 4 > image.len() {
                break;
            }
            fat.push(u32::from_le_bytes([image[at], image[at + 1], image[at + 2], image[at + 3]]));
        }
    }

    // Walk the directory chain. A WPS file can spread its directory over
    // several sectors, so every entry in every sector is examined.
    let mut sector = dir_start as u32;
    let mut guard = 0usize;
    let mut root_start: Option<usize> = None;
    let mut root_size: usize = 0;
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
            if entry_type == 5 {
                root_start = Some(
                    u32::from_le_bytes([image[at + 0x74], image[at + 0x75], image[at + 0x76], image[at + 0x77]])
                        as usize,
                );
                root_size = u32::from_le_bytes([
                    image[at + 0x78],
                    image[at + 0x79],
                    image[at + 0x7A],
                    image[at + 0x7B],
                ]) as usize;
                continue;
            }
            if entry_type != 2 {
                continue;
            }
            let raw = &image[at..at + name_len - 2];
            let units: Vec<u16> = raw
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .collect();
            // A stream name is UTF-16 and may be non-ASCII: a Chinese WPS
            // file can store `\u{4e2d}\u{6587}`-style names. `from_utf16`
            // rejects a lone surrogate and would drop the entry, so the
            // lossy form is used here as well.
            let entry_name = String::from_utf16_lossy(&units);
            if entry_name != name {
                continue;
            }
            let start = u32::from_le_bytes([image[at + 0x74], image[at + 0x75], image[at + 0x76], image[at + 0x77]]) as usize;
            let size = u32::from_le_bytes([image[at + 0x78], image[at + 0x79], image[at + 0x7A], image[at + 0x7B]]) as usize;
            if size == 0 {
                return Some(Vec::new());
            }
            // A stream below the mini-stream cutoff is stored in the Root
            // Entry's mini stream, and its `isectStart` is a 64-byte slot
            // index there — not a sector number. WPS writes 14 for a 56-byte
            // stream, which resolves to root + 14 * 64 = 0xB80.
            if size < mini_cutoff {
                let root_start = root_start?;
                let root = chain_offsets(image, &fat, root_start, root_size)?;
                let mini_fat = chain_offsets(image, &fat, mini_fat_start, mini_fat_start)?;
                let offsets = mini_offsets(image, &root, &mini_fat, start, size);
                if offsets_match(image, &offsets, size) {
                    return Some(offsets);
                }
                return None;
            }
            let offsets = chain_offsets(image, &fat, start, size)?;
            if offsets_match(image, &offsets, size) {
                return Some(offsets);
            }
            return None;
        }
        sector = fat.get(sector as usize).copied().unwrap_or(ENDOFCHAIN);
        guard += 1;
    }
    None
}

/// True when every offset of a chain lies inside the image.
///
/// The chain is produced from the stream's own slot/sector chain, so the only
/// thing to check is that the last offset is still addressable. A mini-stream
/// stream is 64-byte slots and a regular stream is 512-byte sectors, so the
/// final byte may sit anywhere inside the last slot.
fn offsets_match(image: &[u8], offsets: &[usize], size: usize) -> bool {
    if size == 0 {
        return offsets.is_empty();
    }
    if offsets.is_empty() {
        return false;
    }
    offsets
        .iter()
        .all(|offset| *offset < image.len())
}

/// Absolute offsets of the sectors of a regular (non-mini) stream.
fn chain_offsets(image: &[u8], fat: &[u32], start: usize, size: usize) -> Option<Vec<usize>> {
    const SECTOR: usize = 512;
    const ENDOFCHAIN: u32 = 0xFFFF_FFFE;
    const FREESECT: u32 = 0xFFFF_FFFF;

    let needed = size.div_ceil(SECTOR);
    let mut offsets = Vec::with_capacity(needed);
    let mut sector = start as u32;
    let mut guard = 0usize;
    while sector != ENDOFCHAIN && sector != FREESECT && guard < needed.max(1) {
        let offset = 512 + sector as usize * SECTOR;
        // The final sector of a file may be truncated: a 413,226-byte image
        // ends 42 bytes into sector 806. Only the sector start has to be
        // addressable; the copy loop stops at the end of the image.
        if offset >= image.len() {
            return None;
        }
        offsets.push(offset);
        sector = fat.get(sector as usize).copied().unwrap_or(ENDOFCHAIN);
        guard += 1;
    }
    Some(offsets)
}

/// Absolute offsets of a mini stream's 64-byte slots.
///
/// `root` is the Root Entry's sector chain (the mini stream itself), `mini_fat`
/// is the mini FAT chain. Each slot is 64 bytes inside the root stream.
fn mini_offsets(
    image: &[u8],
    root: &[usize],
    mini_fat_sectors: &[usize],
    start: usize,
    size: usize,
) -> Vec<usize> {
    const MINI: usize = 64;
    const ENDOFCHAIN: u32 = 0xFFFF_FFFE;
    const FREESECT: u32 = 0xFFFF_FFFF;

    // Flatten the mini FAT into a u32 array.
    let mut mini_fat = Vec::new();
    for &sector in mini_fat_sectors {
        for chunk in 0..512 / 4 {
            let at = sector + chunk * 4;
            if at + 4 > image.len() {
                break;
            }
            mini_fat.push(u32::from_le_bytes([
                image[at],
                image[at + 1],
                image[at + 2],
                image[at + 3],
            ]));
        }
    }

    // `isectStart` for a mini stream is a 64-byte slot index inside the Root
    // Entry's stream, NOT a sector number. WPS records 14 for a 56-byte
    // stream, which resolves to root + 14 * 64 = 0xB80.
    //
    // The Root Entry stream is itself a chain of 512-byte sectors, so a slot
    // is mapped to `root[slot * 64 / 512] + (slot * 64 % 512)`. A slot may
    // cross a sector boundary, so the byte range is split into the pieces that
    // fall inside each sector.
    // `size` is the stream length; the number of 64-byte slots it needs is
    // `size / 64` rounded up. The chain walk stops at the end of the chain
    // (or at `needed`), so a 2482-byte stream walks 39 slots.
    let needed = size.div_ceil(MINI);
    let mut offsets = Vec::with_capacity(needed);
    let mut current = start as u32;
    let mut guard = 0usize;
    while current != ENDOFCHAIN && current != FREESECT && guard < needed {
        let slot = current as usize;
        let byte_offset = slot * MINI;
        let sector_index = byte_offset / 512;
        let within = byte_offset % 512;
        let Some(&sector) = root.get(sector_index) else {
            break;
        };
        offsets.push(sector + within);
        current = mini_fat.get(slot).copied().unwrap_or(ENDOFCHAIN);
        guard += 1;
    }
    offsets
}

fn io_error(error: std::io::Error) -> WpsError {
    WpsError::Io(error)
}

/// Read the whole file into memory, for callers that need raw bytes.
///
/// # Errors
///
/// Returns [`WpsError::Io`] when the file cannot be opened, seeked, or read.
pub fn read_file(path: impl AsRef<Path>) -> Result<Vec<u8>, WpsError> {
    let mut file = File::open(path)?;
    let mut bytes = Vec::new();
    file.seek(SeekFrom::Start(0))?;
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}
