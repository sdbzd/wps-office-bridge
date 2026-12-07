//! Table row layout carried by binary paragraph formatting.

use crate::float_layout::{
    AnchorOffset, AnchorPosition, EmuRect, PlacedFloat, WrapInsets, WrapMode, WrapSide, position,
};
use crate::page_layout::EMU_PER_TWIP;
use crate::{BinaryRow, FormatRun, PapxRun, Sprm, WpsDocument, WpsError, WpsFormatError, sprm};

const DEFINE_TABLE: u16 = 0xd608;
const CELL_RANGE_VERTICAL_ALIGN: u16 = 0xd62c;
const CELL_VERTICAL_ALIGN_SHIFT: u32 = 7;
const CELL_VERTICAL_ALIGN_MASK: u16 = 0b11 << CELL_VERTICAL_ALIGN_SHIFT;

/// Direct binary `sprmTFAutofit` as stored on a table row.
/// This does not resolve a table style or make a whole-table layout decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryTableAutoFit {
    /// No direct setting was stored on this row.
    Unspecified,
    /// The row explicitly disables automatic column resizing.
    Fixed,
    /// The row explicitly enables automatic column resizing.
    FitContents,
    /// The last stored operand is not a valid Bool8 value.
    Invalid,
}

/// Physical placement evidence carried directly by a binary table row.
///
/// This does not apply inherited styles or identify individual logical tables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BinaryRowPlacement {
    /// No direct positioning modifiers were stored.
    Unspecified,
    /// The stored vertical position explicitly says inline (zero).
    Inline,
    /// A valid direct anchor and a nonzero vertical position were stored.
    Floating(FloatingTablePosition),
    /// Positioning was present, but incomplete or malformed.
    Unresolved,
}

/// Stored row height constraint, in twips.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowHeight {
    Auto,
    AtLeast(u16),
    Exact(u16),
}

/// Preferred table or cell width from a binary table modifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreferredWidth {
    Nil,
    Auto,
    /// Units of one fiftieth of a percentage point.
    Percent(u16),
    Twips(u16),
    Other {
        unit: u8,
        value: u16,
    },
}

/// Effective direct cell margins, in twips, in source cell order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellMargins {
    pub top: u16,
    pub left: u16,
    pub bottom: u16,
    pub right: u16,
}

/// Geometry requested by a binary source cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BinaryCellGeometry {
    pub margins: CellMargins,
    pub preferred_width: Option<PreferredWidth>,
}

/// Direct row and cell geometry for measuring a binary WPS table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryRowGeometry {
    pub height: RowHeight,
    pub preferred_table_width: Option<PreferredWidth>,
    pub cells: Vec<BinaryCellGeometry>,
}

/// Vertical alignment stored in a binary table cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum BinaryCellVerticalAlignment {
    Top = 0,
    Center = 1,
    Bottom = 2,
}

impl BinaryRow {
    /// Read direct vertical alignment in source-cell order, without named styles.
    ///
    /// A cell-range setting after the last table definition overrides TC80.
    /// An absent or reserved stored value is reported as unknown.
    #[must_use]
    pub fn direct_cell_vertical_alignment(
        &self,
        cell: usize,
    ) -> Option<BinaryCellVerticalAlignment> {
        let flags = self.cells.get(cell)?.flags;
        for entry in self
            .properties
            .modifiers
            .iter()
            .rev()
            .take_while(|entry| entry.opcode != DEFINE_TABLE)
            .filter(|entry| entry.opcode == CELL_RANGE_VERTICAL_ALIGN)
        {
            if let Some((range, value)) = cell_range_alignment(&entry.operand, self.cells.len())
                && range.contains(&cell)
            {
                return Some(value);
            }
        }
        BinaryCellVerticalAlignment::from_flags(flags?)
    }

    /// Interpret the stored row defaults and per-cell width and padding overrides.
    /// The preferred widths coexist with the grid edges in the table structure.
    #[must_use]
    pub fn geometry(&self) -> BinaryRowGeometry {
        let mut defaults = CellMargins {
            top: 0,
            left: 108,
            bottom: 0,
            right: 108,
        };
        let mut preferred_table_width = None;
        for modifier in &self.properties.modifiers {
            match (modifier.opcode, modifier.operand.as_slice()) {
                (0xd634, [6, _, _, sides, unit, low, high]) => {
                    defaults.apply(*sides, *unit, u16::from_le_bytes([*low, *high]));
                }
                (0xf614, [unit, low, high]) => {
                    preferred_table_width = Some(preferred_width(*unit, [*low, *high]));
                }
                _ => {}
            }
        }
        let mut cells = vec![
            BinaryCellGeometry {
                margins: defaults,
                preferred_width: None,
            };
            self.cells.len()
        ];
        for modifier in &self.properties.modifiers {
            let (first, limit) = match (modifier.opcode, modifier.operand.as_slice()) {
                (0xd632, [6, first, limit, ..]) | (0xd635, [5, first, limit, ..]) => {
                    (usize::from(*first), usize::from(*limit).min(cells.len()))
                }
                _ => continue,
            };
            let Some(selected) = cells.get_mut(first..limit) else {
                continue;
            };
            match modifier.operand.as_slice() {
                [6, _, _, sides, unit, low, high] => {
                    for cell in selected {
                        cell.margins
                            .apply(*sides, *unit, u16::from_le_bytes([*low, *high]));
                    }
                }
                [5, _, _, unit, low, high] => {
                    let width = preferred_width(*unit, [*low, *high]);
                    for cell in selected {
                        cell.preferred_width = Some(width);
                    }
                }
                _ => {}
            }
        }
        let height = match self.properties.height.unwrap_or_default() {
            0 => RowHeight::Auto,
            value if value < 0 => RowHeight::Exact(value.unsigned_abs()),
            value => RowHeight::AtLeast(value.unsigned_abs()),
        };
        BinaryRowGeometry {
            height,
            preferred_table_width,
            cells,
        }
    }
}

impl BinaryCellVerticalAlignment {
    fn from_value(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Top),
            1 => Some(Self::Center),
            2 => Some(Self::Bottom),
            _ => None,
        }
    }

    fn from_flags(flags: u16) -> Option<Self> {
        Self::from_value(((flags & CELL_VERTICAL_ALIGN_MASK) >> CELL_VERTICAL_ALIGN_SHIFT) as u8)
    }
}

fn cell_range_alignment(
    operand: &[u8],
    count: usize,
) -> Option<(std::ops::Range<usize>, BinaryCellVerticalAlignment)> {
    let [3, first, limit, value] = operand else {
        return None;
    };
    let range = usize::from(*first)..usize::from(*limit);
    if range.is_empty() || range.end > count {
        return None;
    }
    Some((range, BinaryCellVerticalAlignment::from_value(*value)?))
}

impl CellMargins {
    fn apply(&mut self, sides: u8, unit: u8, value: u16) {
        let value = match unit {
            0 => 0,
            3 if value <= 31680 => value,
            _ => return,
        };
        for (side, margin) in [1u8, 2, 4, 8].into_iter().zip([
            &mut self.top,
            &mut self.left,
            &mut self.bottom,
            &mut self.right,
        ]) {
            if sides & side != 0 {
                *margin = value;
            }
        }
    }
}

fn preferred_width(unit: u8, bytes: [u8; 2]) -> PreferredWidth {
    let value = u16::from_le_bytes(bytes);
    match unit {
        0 => PreferredWidth::Nil,
        1 => PreferredWidth::Auto,
        2 => PreferredWidth::Percent(value),
        3 => PreferredWidth::Twips(value),
        _ => PreferredWidth::Other { unit, value },
    }
}

fn valid_geometry_operand(opcode: u16, operand: &[u8]) -> bool {
    let cells = |first, limit| first < limit && limit <= 63;
    let padding = |sides, unit, low, high| {
        sides != 0
            && sides & !0x0f == 0
            && match (unit, u16::from_le_bytes([low, high])) {
                (0, 0) => true,
                (3, width) => width <= 31_680,
                _ => false,
            }
    };
    let width = |unit, low, high, percent_limit| {
        let size = u16::from_le_bytes([low, high]);
        match unit {
            0 if opcode == 0xd635 => true,
            0 | 1 => size == 0,
            2 => size <= percent_limit,
            3 => size <= 31_680,
            _ => false,
        }
    };
    match (opcode, operand) {
        (0xd632, [6, first, limit, sides, unit, low, high]) => {
            cells(*first, *limit) && padding(*sides, *unit, *low, *high)
        }
        (0xd634, [6, 0, 1, sides, unit, low, high]) => padding(*sides, *unit, *low, *high),
        (0xd635, [5, first, limit, unit, low, high]) => {
            cells(*first, *limit) && width(*unit, *low, *high, 5_000)
        }
        (0xf614, [unit, low, high]) => width(*unit, *low, *high, 30_000),
        _ => false,
    }
}

fn row_operand_target_matches(opcode: u16, old: &[u8], new: &[u8]) -> bool {
    let selector_len = match opcode {
        0xd632 | 0xd634 => 4,
        0xd635 => 3,
        _ => return true,
    };
    old.get(..selector_len)
        .is_some_and(|selector| Some(selector) == new.get(..selector_len))
}

/// A floating table's resolved anchor and text distances in EMU.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FloatingTablePosition {
    pub horizontal: AnchorPosition,
    pub vertical: AnchorPosition,
    pub distances: WrapInsets,
    /// Whether collision resolution may leave this table overlapping another.
    pub allow_overlap: bool,
}

impl FloatingTablePosition {
    /// Place a floating table using its measured width and height in EMU.
    /// Supply the reference rectangles for the respective axes. For an MS-DOC
    /// paragraph-relative table, use the preceding paragraph's bottom as the
    /// vertical origin.
    #[must_use]
    pub fn place(
        &self,
        extent: (i64, i64),
        horizontal: EmuRect,
        vertical: EmuRect,
        odd_page: bool,
    ) -> Option<PlacedFloat> {
        let (width, height) = extent;
        if width <= 0
            || height <= 0
            || horizontal.left > horizontal.right
            || vertical.top > vertical.bottom
        {
            return None;
        }
        let left = position(
            Some(&self.horizontal),
            horizontal.left..horizontal.right,
            width,
            odd_page,
        )?;
        let top = position(
            Some(&self.vertical),
            vertical.top..vertical.bottom,
            height,
            odd_page,
        )?;
        self.wrap_at(EmuRect {
            left,
            top,
            right: left.checked_add(width)?,
            bottom: top.checked_add(height)?,
        })
    }

    pub(crate) fn wrap_at(&self, rect: EmuRect) -> Option<PlacedFloat> {
        PlacedFloat::from_geometry(
            rect,
            WrapMode::Square,
            WrapSide::Both,
            WrapInsets::default(),
            self.distances,
            &[],
        )
    }
}

/// Direct row properties as stored in a binary document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableRowProperties {
    /// Horizontal depth in the table hierarchy, starting at 1.
    pub depth: u32,
    /// Logical column boundaries in twips from the initial TDefTable.
    pub column_boundaries: Option<Vec<i16>>,
    /// Explicit header-row value when present.
    pub repeat_header: Option<bool>,
    /// Explicit keep-row-together value when present.
    pub cannot_split: Option<bool>,
    /// Direct row height in twips. Negative values represent exact heights.
    pub height: Option<i16>,
    /// Original property modifiers, including later overrides and extensions.
    pub modifiers: Vec<Sprm>,
}

impl TableRowProperties {
    /// Read the last direct auto-fit modifier (MS-DOC §2.6.3).
    ///
    /// A missing setting is not the same as an explicit fixed layout: a
    /// caller must also consider any inherited style and the other rows
    /// before selecting the layout of the entire table. The preferred width
    /// and stored column boundaries are independent of this flag.
    #[must_use]
    pub fn direct_auto_fit(&self) -> BinaryTableAutoFit {
        match self
            .modifiers
            .iter()
            .rev()
            .find(|entry| entry.opcode == 0x3615)
            .map(|entry| entry.operand.as_slice())
        {
            None => BinaryTableAutoFit::Unspecified,
            Some([0]) => BinaryTableAutoFit::Fixed,
            Some([1]) => BinaryTableAutoFit::FitContents,
            Some(_) => BinaryTableAutoFit::Invalid,
        }
    }

    /// Inspect only the last direct positioning operands on this row.
    ///
    /// Width, borders, and table style identifiers are not placement evidence.
    /// A table anchor without an explicit vertical operand is not enough to
    /// establish a floating boundary. This leaves legacy placement unchanged.
    #[must_use]
    pub fn direct_placement(&self) -> BinaryRowPlacement {
        let mut position = [None; 8];
        for modifier in &self.modifiers {
            let index = match modifier.opcode {
                0x360d => 0, // sprmTPc
                0x940f => 1, // sprmTDyaAbs
                0x940e => 2,
                0x9410 => 3,
                0x9411 => 4,
                0x941e => 5,
                0x941f => 6,
                0x3465 => 7,
                _ => continue,
            };
            position[index] = Some(modifier.operand.as_slice());
        }
        let [reference, vertical, _, _, _, _, _, overlap] = position;
        if position.iter().all(Option::is_none) {
            return BinaryRowPlacement::Unspecified;
        }
        if position[1..7].iter().flatten().any(|p| p.len() != 2)
            || reference.is_some_and(|r| !matches!(r, [b] if ((b >> 6) & 3) != 3 && ((b >> 4) & 3) != 3))
            || overlap.is_some_and(|p| !matches!(p, [0 | 1]))
        {
            return BinaryRowPlacement::Unresolved;
        }
        match vertical {
            Some([0, 0]) => BinaryRowPlacement::Inline,
            Some(_) if reference.is_some() => self
                .floating_position()
                .map_or(BinaryRowPlacement::Unresolved, BinaryRowPlacement::Floating),
            _ => BinaryRowPlacement::Unresolved,
        }
    }

    /// Resolve the row's direct floating-table positioning modifiers.
    /// Use the first row of a binary table when placing the whole table.
    #[must_use]
    pub fn floating_position(&self) -> Option<FloatingTablePosition> {
        let operand = |opcode| {
            self.modifiers
                .iter()
                .rev()
                .find(|entry| entry.opcode == opcode)
                .map(|entry| entry.operand.as_slice())
        };
        let short = |opcode| {
            operand(opcode)
                .and_then(<[u8]>::first_chunk::<2>)
                .copied()
                .map(i16::from_le_bytes)
                .unwrap_or(0)
        };
        let [x, y, left, top, right, bottom] =
            [0x940e, 0x940f, 0x9410, 0x9411, 0x941e, 0x941f].map(short);
        let reference = operand(0x360d).and_then(|bytes| bytes.first()).copied();
        if reference.is_none() && [x, y, left, top, right, bottom] == [0; 6] {
            return None;
        }
        let reference = reference.unwrap_or_default();
        let horizontal = ["column", "margin", "page"].get(usize::from((reference >> 6) & 3))?;
        let vertical = ["margin", "page", "paragraph"].get(usize::from((reference >> 4) & 3))?;
        let axis = |relative_from: &str, stored: i16, alignment: Option<&str>| AnchorPosition {
            relative_from: relative_from.to_owned(),
            offset: alignment.map_or_else(
                || AnchorOffset::Emu((i64::from(stored) - i64::from(stored != 0)) * EMU_PER_TWIP),
                |align| AnchorOffset::Align(align.to_owned()),
            ),
        };
        let x_align = match x {
            0 => Some("left"),
            -4 => Some("center"),
            -8 => Some("right"),
            -12 => Some("inside"),
            -16 => Some("outside"),
            _ => None,
        };
        let y_align = match y {
            -4 => Some("top"),
            -8 => Some("center"),
            -12 => Some("bottom"),
            -16 => Some("inside"),
            -20 => Some("outside"),
            _ => None,
        };
        Some(FloatingTablePosition {
            horizontal: axis(horizontal, x, x_align),
            vertical: axis(vertical, y, y_align),
            distances: WrapInsets {
                left: i64::from(left) * EMU_PER_TWIP,
                top: i64::from(top) * EMU_PER_TWIP,
                right: i64::from(right) * EMU_PER_TWIP,
                bottom: i64::from(bottom) * EMU_PER_TWIP,
            },
            allow_overlap: operand(0x3465) != Some(&[1]),
        })
    }
}

impl WpsDocument {
    /// Read table rows whose format and text both identify a row terminator.
    ///
    /// Each CP range describes the row terminator run, which can be used to
    /// locate the editable inline properties. The range can be shorter than
    /// the row's text. All stories are included.
    ///
    /// # Errors
    ///
    /// Returns an error for an unreadable PAPX or malformed row definition.
    pub fn table_rows(&self) -> Result<Vec<FormatRun<TableRowProperties>>, WpsError> {
        let units: Vec<_> = self.text.encode_utf16().collect();
        let mut rows = Vec::new();
        for run in self.paragraph_runs()? {
            let marker = units.get(run.cp.end.saturating_sub(1) as usize);
            if matches!(marker, Some(7 | 13))
                && let Some(record) = self.table_row_properties(&run.record)?
                && (marker == Some(&7) || record.depth > 1)
            {
                rows.push(FormatRun { cp: run.cp, record });
            }
        }
        Ok(rows)
    }

    /// Read the initial layout and direct modifiers of a table row terminator.
    ///
    /// Use the PAPX records provided by [`Self::formatting`]. Returns `None`
    /// for ordinary paragraphs and cell terminators. Conditional table
    /// styles and later column operations are represented by their source
    /// modifiers.
    ///
    /// # Errors
    ///
    /// Returns an error for an unreadable external PAPX or malformed row
    /// geometry.
    pub fn table_row_properties(
        &self,
        run: &PapxRun,
    ) -> Result<Option<TableRowProperties>, WpsError> {
        let properties = self.paragraph_properties(run)?;
        let modifiers = sprm::parse(&properties)?;
        let value = |opcode| {
            modifiers
                .iter()
                .rev()
                .find(|entry| entry.opcode == opcode)
                .map(|entry| entry.operand.as_slice())
        };
        let boolean = |opcode| {
            value(opcode)
                .and_then(|bytes| bytes.first())
                .and_then(|value| match value {
                    0 => Some(false),
                    1 => Some(true),
                    _ => None,
                })
        };
        let inner = boolean(0x244c) == Some(true);
        if !inner && boolean(0x2417) != Some(true) {
            return Ok(None);
        }
        let depth = value(0x6649)
            .and_then(|bytes| bytes.first_chunk::<4>())
            .copied()
            .map(u32::from_le_bytes)
            .filter(|&value| value != 0)
            .unwrap_or(if inner { 2 } else { 1 });
        let height = value(0x9407)
            .and_then(|bytes| bytes.first_chunk::<2>())
            .copied()
            .map(i16::from_le_bytes);
        let column_boundaries = value(0xd608).map(column_boundaries).transpose()?;
        Ok(Some(TableRowProperties {
            depth,
            column_boundaries,
            repeat_header: boolean(0x3404),
            cannot_split: boolean(0x3466).or_else(|| boolean(0x3403)),
            height,
            modifiers,
        }))
    }
}

fn column_boundaries(operand: &[u8]) -> Result<Vec<i16>, WpsError> {
    let Some(&count) = operand.get(2).filter(|&&value| value <= 63) else {
        return Err(WpsFormatError::Inconsistent("invalid TDefTable column count".into()).into());
    };
    let bytes = operand
        .get(3..3 + (usize::from(count) + 1) * 2)
        .ok_or_else(|| WpsFormatError::Truncated("TDefTable column edges".into()))?;
    let values: Vec<_> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(i16::from_le_bytes)
        .collect();
    if values.windows(2).any(|pair| pair[0] > pair[1]) {
        return Err(WpsFormatError::Inconsistent("unordered TDefTable column edges".into()).into());
    }
    Ok(values)
}

impl WpsDocument {
    pub(crate) fn replace_cell_vertical_alignment(
        &mut self,
        cp: u32,
        cell: usize,
        alignment: BinaryCellVerticalAlignment,
    ) -> Result<(), WpsError> {
        let tables = self.table_structure()?;
        let row = tables
            .iter()
            .flat_map(|table| &table.rows)
            .find(|row| row.cp.end.checked_sub(1) == Some(cp))
            .ok_or_else(|| WpsError::Write("CP is not a table row mark".into()))?;
        let original_flags = row.cells.get(cell).and_then(|cell| cell.flags).ok_or_else(|| {
            WpsError::Write("cell has no stored binary descriptor".into())
        })?;
        self.edit_direct_papx(cp, |document, run, modifiers| {
            document
                .table_row_properties(run)?
                .ok_or_else(|| WpsError::Write("selected PAPX is not a table row".into()))?;
            if modifiers.iter().any(|entry| matches!(entry.opcode, 0x7621 | 0x5622)) {
                return Err(WpsError::Write("table cell definitions move within the row".into()));
            }
            let mut definitions = modifiers
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.opcode == DEFINE_TABLE);
            let (index, definition) = definitions
                .next()
                .ok_or_else(|| WpsError::Write("missing table cell definition".into()))?;
            if definitions.next().is_some() {
                return Err(WpsError::Write("repeated table cell definitions".into()));
            }
            let mut operand = definition.operand.clone();
            let count = operand.get(2).copied().map_or(0, usize::from);
            if cell >= count || count != row.cells.len() || count > 63 {
                return Err(WpsError::Write("ambiguous table cell definition count".into()));
            }
            for entry in modifiers[index + 1..]
                .iter()
                .filter(|entry| entry.opcode == CELL_RANGE_VERTICAL_ALIGN)
            {
                let (range, _) = cell_range_alignment(&entry.operand, count)
                    .ok_or_else(|| WpsError::Write("invalid cell alignment override".into()))?;
                if range.contains(&cell) {
                    return Err(WpsError::Write("cell alignment uses a range override".into()));
                }
            }
            // Length word, column count, boundary array, then 20-byte TC80 records.
            let at = 3 + 2 * (count + 1) + 20 * cell;
            let descriptor = operand.get_mut(at..at + 20)
                .ok_or_else(|| WpsError::Write("incomplete binary cell descriptor".into()))?;
            let flags = u16::from_le_bytes([descriptor[0], descriptor[1]]);
            if flags != original_flags || BinaryCellVerticalAlignment::from_flags(flags).is_none() {
                return Err(WpsError::Write("unknown or mismatched cell flags".into()));
            }
            let updated = (flags & !CELL_VERTICAL_ALIGN_MASK)
                | (u16::from(alignment as u8) << CELL_VERTICAL_ALIGN_SHIFT);
            if updated == flags {
                return Ok(Vec::new());
            }
            descriptor[..2].copy_from_slice(&updated.to_le_bytes());
            Ok(vec![(index, operand)])
        })
    }

    pub(crate) fn replace_row_operand(
        &mut self,
        cp: u32,
        opcode: u16,
        operand: &[u8],
    ) -> Result<(), WpsError> {
        let valid = match opcode {
            0x3403 | 0x3404 | 0x3466 => matches!(operand, [0 | 1]),
            0x9407 => operand.len() == 2,
            _ => valid_geometry_operand(opcode, operand),
        };
        if !valid {
            return Err(WpsError::Write(
                "invalid or unsupported table row operand".into(),
            ));
        }
        self.edit_direct_papx(cp, |document, run, modifiers| {
            document
                .table_row_properties(run)?
                .ok_or_else(|| WpsError::Write("selected PAPX is not a table row".into()))?;
            let mut selected = None;
            for (index, entry) in modifiers.iter().enumerate() {
                if entry.opcode == opcode
                    && row_operand_target_matches(opcode, &entry.operand, operand)
                    && (entry.operand.len() != operand.len() || selected.replace(index).is_some())
                {
                    return Err(WpsError::Write(
                        "table modifier is incomplete or repeated".into(),
                    ));
                }
            }
            let index = selected.ok_or_else(|| {
                WpsError::Write(format!("table modifier {opcode:#06x} is absent"))
            })?;
            Ok(vec![(index, operand.to_vec())])
        })
    }

    pub(crate) fn edit_direct_papx(
        &mut self,
        cp: u32,
        select: impl FnOnce(&Self, &PapxRun, &[Sprm]) -> Result<Vec<(usize, Vec<u8>)>, WpsError>,
    ) -> Result<(), WpsError> {
        let piece = self
            .clx
            .pieces
            .iter()
            .find(|piece| (piece.cp_start..piece.cp_end).contains(&cp))
            .ok_or_else(|| WpsError::Write("paragraph CP outside piece table".into()))?;
        let width = if piece.compressed { 1 } else { 2 };
        let fc = piece.byte_offset() as u64 + u64::from(cp - piece.cp_start) * width;
        let fc = u32::try_from(fc).map_err(|_| WpsError::Write("paragraph FC overflow".into()))?;

        use crate::fkp::{self, FKP_PAGE_SIZE};
        let block = self
            .table_block(fkp::RGFCLCB_PLCF_BTE_PAPX)?
            .ok_or_else(|| WpsError::Write("missing PAPX index".into()))?;
        let entries = fkp::parse_plcf_bte(block)?;
        let mut matching = entries
            .iter()
            .filter(|entry| (entry.fc_start..entry.fc_end).contains(&fc));
        let entry = matching
            .next()
            .ok_or_else(|| WpsError::Write("CP has no PAPX page".into()))?;
        if matching.next().is_some()
            || entries.iter().filter(|item| item.pn == entry.pn).count() != 1
        {
            return Err(WpsError::Write(
                "PAPX index has overlapping or shared entries".into(),
            ));
        }
        let word = self
            .container
            .require(crate::container::STREAM_WORD_DOCUMENT)?;
        let page = fkp::fkp_page(word, entry.pn)?;
        let runs = fkp::parse_papx_fkp_page(page)?;
        let mut matching = runs
            .iter()
            .enumerate()
            .filter(|(_, run)| (run.fc_start..run.fc_end).contains(&fc));
        let (index, run) = matching
            .next()
            .ok_or_else(|| WpsError::Write("CP has no PAPX run".into()))?;
        if matching.next().is_some() {
            return Err(WpsError::Write("CP has overlapping PAPX runs".into()));
        }
        let (record_start, payload) = fkp::papx_payload(page, index)
            .ok_or_else(|| WpsError::Write("PAPX has no inline properties".into()))?;
        for other in (0..runs.len()).filter(|&other| other != index) {
            if let Some((start, range)) = fkp::papx_payload(page, other)
                && start < payload.end
                && record_start < range.end
            {
                return Err(WpsError::Write("shared inline PAPX properties".into()));
            }
        }
        let external = self.external_papx(run)?;
        let resolved = self.paragraph_properties(run)?;
        let modifiers = sprm::parse(&resolved)?;
        let edits = select(self, run, &modifiers)?;
        let mut positions = Vec::with_capacity(modifiers.len());
        let mut at = 0;
        for entry in &modifiers {
            if resolved.get(at..at + 2) != Some(&entry.opcode.to_le_bytes())
                || resolved.get(at + 2..at + 2 + entry.operand.len()) != Some(&entry.operand)
            {
                return Err(WpsError::Write(
                    "PAPX modifier offsets are ambiguous".into(),
                ));
            }
            positions.push(at + 2);
            at += 2 + entry.operand.len();
        }
        use crate::container::{STREAM_DATA, STREAM_WORD_DOCUMENT};
        let mut updates = std::collections::BTreeMap::<&str, Vec<u8>>::new();
        let mut checked_external = false;
        let mut selected = std::collections::BTreeSet::new();
        for (modifier, operand) in edits {
            let &at = positions
                .get(modifier)
                .ok_or_else(|| WpsError::Write("unknown PAPX modifier".into()))?;
            if operand.is_empty()
                || operand.len() != modifiers[modifier].operand.len()
                || !selected.insert(modifier)
            {
                return Err(WpsError::Write("invalid or repeated PAPX edit".into()));
            }
            let page_offset = entry.pn as usize * FKP_PAGE_SIZE + payload.start;
            let (stream, byte) = if let Some((range, append_inline)) = &external {
                if at - 2 < range.len() && at + operand.len() > range.len() {
                    return Err(WpsError::Write(
                        "modifier crosses the external PAPX boundary".into(),
                    ));
                }
                if at < range.len() {
                    if !checked_external {
                        for item in &entries {
                            let other = fkp::fkp_page(word, item.pn)?;
                            for (other_index, other) in
                                fkp::parse_papx_fkp_page(other)?.iter().enumerate()
                            {
                                if (item.pn, other_index) != (entry.pn, index)
                                    && let Some((other, _)) = self.external_papx(other)?
                                    && range.start - 2 < other.end
                                    && other.start - 2 < range.end
                                {
                                    return Err(WpsError::Write(
                                        "shared external PAPX properties".into(),
                                    ));
                                }
                            }
                        }
                        checked_external = true;
                    }
                    (STREAM_DATA, range.start + at)
                } else {
                    if !append_inline {
                        return Err(WpsError::Write(
                            "modifier lies outside external PAPX".into(),
                        ));
                    }
                    (STREAM_WORD_DOCUMENT, page_offset + 6 + at - range.len())
                }
            } else {
                (STREAM_WORD_DOCUMENT, page_offset + at)
            };
            if let std::collections::btree_map::Entry::Vacant(entry) = updates.entry(stream) {
                entry.insert(self.container.require(stream)?.to_vec());
            }
            let destination = updates
                .get_mut(stream)
                .and_then(|bytes| bytes.get_mut(byte..byte + operand.len()))
                .ok_or_else(|| WpsError::Write("PAPX edit exceeds its stream".into()))?;
            destination.copy_from_slice(&operand);
        }
        for (stream, bytes) in updates {
            self.container.set(stream, bytes);
        }
        Ok(())
    }
}
