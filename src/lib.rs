//! WPS Office format-faithful reader/writer.
//!
//! # Scope
//!
//! `.wps` is an OLE2 compound file whose `WordDocument` stream carries a
//! MS-DOC FIB (word identifier `0xA5EC`). The container is byte-compatible
//! with [MS-CFB]; the record tree is MS-DOC with WPS-specific additions.
//!
//! Fidelity levels:
//!
//! | level | meaning |
//! |---|---|
//! | L1 | text readable, WPS opens the file |
//! | L2 | paragraph text, styles, tables and character formatting preserved |
//! | L3 | byte-exact apart from the intended edit |
//!
//! Both **L2** and **L3** are implemented. L3 rewrites the container in place,
//! so every byte outside the intended edit is preserved: the FAT, DIFAT, the
//! mini stream and every stream's sector chain stay untouched.
//!
//! # Quick start
//!
//! ```no_run
//! use wpsio::WpsDocument;
//!
//! // Read the text.
//! let mut doc = WpsDocument::open("input.wps")?;
//! println!("{}", doc.text);
//!
//! // L3: replace the text with the same number of UTF-16 units.
//! doc.set_text_in_place("Hello WPS")?;
//! doc.to_container().write_in_place("output.wps")?;
//! # Ok::<(), wpsio::WpsError>(())
//! ```
//!
//! # Unknown-record preservation
//!
//! Every record that is not understood is retained verbatim together with its
//! original position and re-emitted in the same order. Understanding a record
//! is never required to preserve it.
//!
//! # Container rules
//!
//! Two facts drive the whole implementation:
//!
//! * A directory entry's `isectStart` is a **64-byte mini-stream slot index**
//!   when the stream is below 4096 bytes, not a sector number.
//! * The mini stream is a contiguous arena, so a slot's absolute offset is
//!   `root[slot * 64 / 512] + (slot * 64 % 512)`.
//!
//! See [`container::locate_stream`] for the implementation.

pub mod container;
pub mod data;
pub mod errors;
pub mod fib;
pub mod fonts;
pub mod record;
pub mod piece;
pub mod fkp;
pub mod sprm;
pub mod sprm_table;
pub mod doc;
pub mod stsh;
pub mod sep;
pub mod dop;
pub mod fld;
pub mod subdoc;
pub mod et;
pub mod dps;
pub mod format;

pub use doc::WpsDocument;
pub use data::{Picture, PictureKind, Picf, pictures};
pub use errors::{WpsError, WpsFormatError, WpsUnsupportedError, WpsWriteError};
pub use fonts::{Font, parse as parse_fonts};
pub use piece::{Clx, Piece};
pub use fkp::{FkpEntry, PapxRun, build_plcf_bte, parse_papx_fkp_page, parse_plcf_bte};
pub use sprm::{Alignment, CharAttr, ParaAttr, Sprm, VertAlign};
pub use stsh::{StyleSheet, Std};
pub use et::{Record, Workbook, build_records, parse_records};
pub use dps::{Presentation, Zip, ZipEntry};
pub use format::{App, Format, Payload, identify};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
