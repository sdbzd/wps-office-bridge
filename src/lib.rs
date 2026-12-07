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
//! The preserving Writer path is [`WriterSource`]. Binary input exposes
//! [`Formatting`] and supports length-preserving edits. OOXML input provides
//! the complete original package for an OOXML engine. The legacy
//! [`WpsDocument::set_text`] operation can discard structured formatting.
//!
//! # Quick start
//!
//! ```no_run
//! // Read the text.
//! use wpsio::WriterSource;
//! let original = std::fs::read("input.wps")?;
//! if let WriterSource::Binary(mut source) = WriterSource::from_bytes(&original)? {
//!     println!("{}", source.document().text);
//!     source.replace_text_range(0..5, "Hello")?;
//!     std::fs::write("output.wps", source.to_bytes()?.as_ref())?;
//! }
//! # Ok::<(), wpsio::WpsError>(())
//! ```
//!
//! # Unknown-record preservation
//!
//! The preserving binary export patches the original compound-file image.
//! All bytes outside the selected text can be carried through without decoding
//! the records or WPS extensions that own them.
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
pub mod formatting;
pub mod ooxml;
pub mod ooxml_table;
mod ooxml_wordart;
mod ooxml_shape_outline;
pub use ooxml_shape_outline::{DrawingLinePaint, DrawingShapeOutline};
mod ooxml_columns;
mod word_xml;
pub mod ooxml_styles;
pub mod style_cascade;
mod list_label;
mod ooxml_numbering;
mod table_conditions;
mod theme_parts;
mod theme_colors;
pub mod theme_fonts;
pub mod opc;
pub mod layout;
pub mod float_layout;
mod vml_float;
pub mod page_layout;
mod page_footnotes;
pub mod text_layout;
pub mod table_layout;
mod binary_table_borders;
pub mod binary_table;
mod binary_table_styles;
pub mod binary_cascade;
mod piece_format;
mod header_footer;
mod ooxml_headers;
mod binary_headers;
mod binary_comments;
mod binary_equations;
pub use binary_equations::BinaryEquationReference;
pub use binary_comments::BinaryComment;
mod binary_textboxes;
pub use binary_textboxes::{BinaryTextbox, BinaryTextboxStory};
mod binary_footnotes;
mod binary_toc;
mod binary_drop_cap;
mod binary_notes_settings;
mod binary_float;
mod binary_ruby;
mod binary_numbering;
mod binary_list_labels;
pub mod writer;

pub use doc::WpsDocument;
pub use binary_float::{
    BinaryAnchorStory, BinaryFloatingAnchor, BinaryGroupShape, BinaryShapeGroup, OfficeArtBounds,
    PositionedGroupShape,
};
pub use binary_ruby::BinaryRubyAnnotation;
pub use binary_drop_cap::{BinaryDropCap, DropCapPosition};
pub use binary_toc::{BinaryCachedToc, BinaryCachedTocParagraph};
pub use binary_footnotes::{
    BinaryFootnoteTableBinding,
    BinaryEndnote, BinaryEndnoteStories, BinaryFootnote, BinaryFootnoteStories,
};
pub use binary_notes_settings::{
    BinaryLegacyNoteNumbering, BinaryLegacyNoteNumberingSettings, BinaryNoteNumbering,
    BinaryNoteLabel, BinaryNoteNumberingSettings, BinaryNoteRestart,
};
pub use formatting::{FormatRun, Formatting};
pub use ooxml::OoxmlWriter;
pub use ooxml_wordart::VmlTextPath;
pub use ooxml_table::{OoxmlCell, OoxmlFloatingTable, OoxmlRow, OoxmlTable, TableCellAddress};
pub use ooxml_styles::{OoxmlStyle, OoxmlStyleSheet};
pub use list_label::ListSuffix;
pub use ooxml_numbering::{OoxmlListLabel, OoxmlPictureBullet};
pub use style_cascade::{
    EffectiveParagraph, EffectiveRun, EffectiveStory, EffectiveTable, EffectiveTableRow, WordProperties, WordProperty,
};
pub use theme_colors::{ThemeColors, ThemeSwatch, WordColor};
pub use theme_fonts::{FontFamilies, ThemeFontLanguages, ThemeFontSet, ThemeFonts};
pub use opc::{Relationship, RelationshipTarget};
pub use layout::SectionLayout;
pub use table_layout::{BinaryCellGeometry, BinaryCellVerticalAlignment, BinaryRowGeometry, BinaryRowPlacement, BinaryTableAutoFit, CellMargins, FloatingTablePosition, PreferredWidth, RowHeight, TableRowProperties};
pub use binary_table_styles::{BinaryCellStyle, BinaryTableStyleSheet};
mod binary_character_color;
mod binary_character_position;
mod binary_character_spacing;
pub use binary_character_spacing::BinaryCharacterSpacing;
pub use binary_character_position::{BinaryCharacterPosition, BinaryScriptPosition};
mod binary_color_ref;
pub use binary_color_ref::{BinaryBorderColor, BinaryColorRef};
pub use binary_table_borders::{
    BinaryCellBorderOverrides, BinaryRowBorders, BinaryTableBorder,
};
pub use binary_table::{BinaryCell, BinaryRow, BinaryRowPlacementRun, BinaryTable};
pub use binary_cascade::BinaryFormatting;
mod binary_paragraph_borders;
pub use binary_paragraph_borders::{BinaryParagraphBorder, BinaryParagraphBorders, BinaryParagraphBorderSide};
pub use binary_table_borders::BinaryTableBorder as BinaryParagraphBorderStyle;
mod binary_paragraph_shading;
pub use binary_paragraph_shading::BinaryParagraphShading;
mod binary_shading;
pub use binary_shading::BinaryShading;
mod binary_character_shading;
pub use binary_character_shading::BinaryCharacterShading;
mod character_emphasis;
pub use character_emphasis::EmphasisMark;
mod binary_character_underline;
pub use binary_character_underline::{BinaryCharacterUnderline, BinaryUnderlineKind};
mod binary_character_strike;
pub use binary_character_strike::BinaryCharacterStrike;
mod binary_character_visibility;
pub use binary_character_visibility::BinaryCharacterVisibility;
mod binary_paragraph_alignment;
pub use binary_paragraph_alignment::BinaryParagraphAlignment;
mod binary_line_spacing;
pub use binary_line_spacing::BinaryLineSpacing;
mod binary_tabs;
pub use binary_tabs::{BinaryTabAlignment, BinaryTabLeader, BinaryTabStop};
pub use binary_list_labels::{BinaryListCounter, BinaryListLabel};
mod binary_highlight;
pub use binary_highlight::BinaryHighlight;
pub use binary_numbering::{BinaryListLevel, BinaryListSelection, BinaryNumbering};
pub use header_footer::{HeaderFooterSlot, SectionHeaders};
pub use ooxml_headers::OoxmlHeaderFooter;
pub use writer::{BinaryWriter, WriterSource};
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
