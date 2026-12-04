//! OLE2 compound-file layer.
//!
//! The `.wps` container is a plain [MS-CFB] file. This module isolates the
//! container dependency so that the record layer never touches it, and so the
//! L2 rebuild can later be swapped for an in-place sector writer (L3).

use std::collections::HashSet;
use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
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
        Self::from_reader(Cursor::new(data))
    }

    /// Read every stream in directory order.
    ///
    /// # Errors
    ///
    /// Returns [`WpsError::Io`] when reading fails, and [`WpsError::Container`]
    /// when the reader does not hold a valid OLE2 compound file.
    pub fn from_reader<R: Read + Seek>(mut reader: R) -> Result<Self, WpsError> {
        let mut cf = cfb::CompoundFile::open(&mut reader).map_err(io_error)?;

        let paths: Vec<_> = cf
            .walk()
            .filter(|e| e.is_stream())
            .map(|e| e.path().to_owned())
            .collect();

        let mut streams = Vec::with_capacity(paths.len());
        for path in paths {
            let mut stream = cf.open_stream(&path).map_err(io_error)?;
            let mut bytes = Vec::new();
            stream.read_to_end(&mut bytes).map_err(io_error)?;
            // CFB lookup and the public stream API use slash-separated names
            // regardless of the host PathBuf separators.
            let name = path
                .components()
                .filter_map(|component| match component {
                    std::path::Component::Normal(name) => Some(name.to_string_lossy()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("/");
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
        let bytes = self.to_bytes()?;
        std::fs::write(path, bytes)?;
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
        let mut cf = cfb::CompoundFile::open(Cursor::new(&*bytes)).map_err(io_error)?;
        let mut patches = Vec::new();
        let mut rewritten = 0;
        let sector_size =
            sector_size(bytes).ok_or_else(|| WpsError::Write("invalid CFB sector size".into()))?;
        for stream in &self.streams {
            let mut existing = cf.open_stream(&stream.name).map_err(io_error)?;
            if existing.len() != stream.bytes.len() as u64 {
                return Err(WpsError::Write(format!("{} changed length", stream.name)));
            }
            let mut original = Vec::new();
            existing.read_to_end(&mut original).map_err(io_error)?;
            rewritten += stream.bytes.len();
            if original == stream.bytes {
                continue;
            }
            let offsets = locate_stream(bytes, &stream.name)
                .ok_or_else(|| WpsError::Write(format!("cannot locate {}", stream.name)))?;
            let slot_size = if original.len() < 4096 {
                64
            } else {
                sector_size
            };
            for ((&offset, old), new) in offsets
                .iter()
                .zip(original.chunks(slot_size))
                .zip(stream.bytes.chunks(slot_size))
            {
                if bytes.get(offset..offset + old.len()) != Some(old) {
                    return Err(WpsError::Write(format!(
                        "cannot verify location of {}",
                        stream.name
                    )));
                }
                patches.push((offset, new));
            }
        }
        drop(cf);

        patches.sort_by_key(|(offset, _)| *offset);
        if patches.windows(2).any(|w| w[0].0 + w[0].1.len() > w[1].0) {
            return Err(WpsError::Write("overlapping CFB streams".into()));
        }
        for (offset, data) in patches {
            bytes[offset..offset + data.len()].copy_from_slice(data);
        }
        Ok(rewritten)
    }

    /// Serialise the streams into a new compound file in memory.
    ///
    /// # Errors
    ///
    /// Returns an error if the CFB writer rejects a stream or storage name.
    pub fn to_bytes(&self) -> Result<Vec<u8>, WpsError> {
        let mut cf = cfb::CompoundFile::create(Cursor::new(Vec::new())).map_err(io_error)?;
        for stream in &self.streams {
            if let Some(parent) = Path::new(&stream.name).parent()
                && !parent.as_os_str().is_empty()
            {
                cf.create_storage_all(parent).map_err(io_error)?;
            }
            let mut writer = cf.create_stream(&stream.name).map_err(io_error)?;
            writer.write_all(&stream.bytes).map_err(io_error)?;
            writer.flush().map_err(io_error)?;
        }
        cf.flush().map_err(io_error)?;
        Ok(cf.into_inner().into_inner())
    }
}

/// Locate a stream's sector chain inside an OLE2 container image.
///
/// Returns the absolute byte offsets of the stream's sectors, in order. A
/// stream at or below the mini-stream cutoff is resolved through the mini
/// FAT, whose sectors live inside the Root Entry's own stream.
#[must_use]
pub fn locate_stream(image: &[u8], name: &str) -> Option<Vec<usize>> {
    const END: u32 = 0xffff_fffe;
    let sector_size = sector_size(image)?;
    let sector_offset = |id: u32| -> Option<usize> {
        let offset = (id as usize).checked_add(1)?.checked_mul(sector_size)?;
        (offset < image.len()).then_some(offset)
    };
    let sector = |id| {
        let offset = sector_offset(id)?;
        image.get(offset..offset.checked_add(sector_size)?)
    };

    // Collect FAT sectors from both the header and the chained DIFAT.
    let fat_count = word(image, 0x2c)? as usize;
    let mut fat_sectors = Vec::new();
    for at in (0x4c..512).step_by(4).take(fat_count) {
        fat_sectors.push(word(image, at)?);
    }
    let mut difat = word(image, 0x44)?;
    let mut visited = HashSet::new();
    while fat_sectors.len() < fat_count {
        if !visited.insert(difat) {
            return None;
        }
        let data = sector(difat)?;
        let remaining = fat_count - fat_sectors.len();
        fat_sectors.extend(
            data[..sector_size - 4]
                .as_chunks::<4>()
                .0
                .iter()
                .take(remaining)
                .map(|&pair| u32::from_le_bytes(pair)),
        );
        difat = word(data, sector_size - 4)?;
    }
    let mut fat = Vec::new();
    visited.clear();
    for id in fat_sectors {
        if !visited.insert(id) {
            return None;
        }
        fat.extend(
            sector(id)?
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&pair| u32::from_le_bytes(pair)),
        );
    }

    let directory: Vec<_> = sector_chain(&fat, word(image, 0x30)?, None)?
        .into_iter()
        .map(sector)
        .collect::<Option<_>>()?;
    let entries_per_sector = sector_size / 128;
    let entry = |id: u32| {
        let id = id as usize;
        let offset = id % entries_per_sector * 128;
        directory
            .get(id / entries_per_sector)?
            .get(offset..offset + 128)
    };
    let root = entry(0)?;
    let mut parent = root;
    for component in name.trim_start_matches('/').split('/') {
        let mut pending = vec![word(parent, 0x4c)?];
        let mut seen = HashSet::new();
        let found = loop {
            let id = pending.pop()?;
            if id >= END {
                continue;
            }
            if !seen.insert(id) {
                return None;
            }
            let candidate = entry(id)?;
            let name_len = u16::from_le_bytes(candidate.get(0x40..0x42)?.try_into().ok()?) as usize;
            if !(2..=64).contains(&name_len) || !name_len.is_multiple_of(2) {
                return None;
            }
            let units: Vec<u16> = candidate[..name_len - 2]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&pair| u16::from_le_bytes(pair))
                .collect();
            if String::from_utf16_lossy(&units) == component {
                break candidate;
            }
            pending.extend([word(candidate, 0x44)?, word(candidate, 0x48)?]);
        };
        parent = found;
    }
    if parent[0x42] != 2 {
        return None;
    }
    let size_of = |entry: &[u8]| {
        let value = if sector_size == 512 {
            word(entry, 0x78)? as u64
        } else {
            u64::from_le_bytes(entry.get(0x78..0x80)?.try_into().ok()?)
        };
        usize::try_from(value).ok()
    };
    let size = size_of(parent)?;
    if size == 0 {
        return Some(Vec::new());
    }
    let first = word(parent, 0x74)?;
    let (offsets, slot_size) = if size < 4096 {
        let mini_fat_count = word(image, 0x40)? as usize;
        let mini_fat: Vec<_> = sector_chain(&fat, word(image, 0x3c)?, Some(mini_fat_count))?
            .into_iter()
            .map(sector)
            .collect::<Option<Vec<_>>>()?
            .into_iter()
            .flat_map(|data| {
                data.as_chunks::<4>()
                    .0
                    .iter()
                    .map(|&pair| u32::from_le_bytes(pair))
            })
            .collect();
        let root_size = size_of(root)?;
        let root_chain = sector_chain(
            &fat,
            word(root, 0x74)?,
            Some(root_size.div_ceil(sector_size)),
        )?;
        let offsets = sector_chain(&mini_fat, first, Some(size.div_ceil(64)))?
            .into_iter()
            .map(|slot| {
                let offset = (slot as usize).checked_mul(64)?;
                if offset >= root_size {
                    return None;
                }
                let base = sector_offset(*root_chain.get(offset / sector_size)?)?;
                base.checked_add(offset % sector_size)
            })
            .collect::<Option<Vec<_>>>()?;
        (offsets, 64)
    } else {
        let offsets = sector_chain(&fat, first, Some(size.div_ceil(sector_size)))?
            .into_iter()
            .map(sector_offset)
            .collect::<Option<Vec<_>>>()?;
        (offsets, sector_size)
    };
    offsets
        .iter()
        .enumerate()
        .all(|(slot, &offset)| {
            let len = (size - slot * slot_size).min(slot_size);
            offset
                .checked_add(len)
                .is_some_and(|end| end <= image.len())
        })
        .then_some(offsets)
}

fn sector_size(image: &[u8]) -> Option<usize> {
    if !image.starts_with(&crate::format::OLE2_MAGIC) {
        return None;
    }
    match image.get(0x1e..0x20)? {
        [9, 0] => Some(512),
        [12, 0] => Some(4096),
        _ => None,
    }
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn sector_chain(fat: &[u32], first: u32, expected: Option<usize>) -> Option<Vec<u32>> {
    const END: u32 = 0xffff_fffe;
    let mut chain = Vec::new();
    let mut seen = HashSet::new();
    let mut next = first;
    while next != END {
        if expected == Some(chain.len()) || !seen.insert(next) {
            return None;
        }
        chain.push(next);
        next = *fat.get(next as usize)?;
    }
    expected
        .is_none_or(|count| count == chain.len())
        .then_some(chain)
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
