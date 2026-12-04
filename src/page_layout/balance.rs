use super::{
    EmuRect, FlowBreak, FlowCursor, MeasuredParagraph, MeasuredSection, PageColumns, PageSection,
    PlannedPage, PositionedLine, SectionStart, WpsDocument, WpsError, paginate_paragraphs,
};

mod source_tail;
pub use source_tail::{
    BalancedSourceTail, ColumnTailLine, ColumnTailParagraph, PositionedSourceLine,
    balance_source_column_tail,
};

/// Paginate measured paragraph sections with column balancing at continuous
/// section breaks. A compatible next section starts below the preceding text
/// on the same page, including when its column count changes.
///
/// Lines must already be measured for their section's nominal column width.
/// Unequal-width columns and page fragments with manual column breaks retain
/// their original flow. The final section needs a following continuous section
/// to request balancing.
///
/// # Errors
/// Returns an error for invalid measurements or page geometry.
pub fn paginate_balanced_columns(
    sections: &[MeasuredSection<'_>],
) -> Result<Vec<PlannedPage>, WpsError> {
    paginate_paragraphs(sections, true)
}

/// A balanced section tail measured separately at each column width.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BalancedColumnTail {
    /// The next continuous section can begin at this page coordinate.
    pub bottom: i64,
    /// Lines retain paragraph indices within the supplied tail. The section
    /// index is zero and line indices refer to the selected column's measurement.
    pub lines: Vec<PositionedLine>,
}

/// Balance an already identified section tail made of complete paragraphs.
///
/// Supply one measurement slice for each column, in reading order as
/// returned by [`PageSection::column_rectangles`]. Each slice represents
/// the same source paragraphs, wrapped at that column's actual width. This
/// keeps each paragraph and its keep-with-next chain in a single column.
/// Pass the top of the available band and the physical page parity.
/// Returns no plan if explicit breaks are present or no partition fits.
///
/// # Errors
/// Returns an error for invalid geometry, inconsistent input slices or
/// nonpositive line heights.
pub fn balance_column_tail(
    setup: &PageSection,
    odd_page: bool,
    top: i64,
    measurements: &[&[MeasuredParagraph]],
) -> Result<Option<BalancedColumnTail>, WpsError> {
    use super::invalid;

    let columns = setup.column_rectangles(odd_page)?;
    if measurements.len() != columns.len() || top < columns[0].top || top > columns[0].bottom {
        return Err(invalid("invalid measured column tail geometry"));
    }
    let first = measurements[0];
    let mut active = Vec::new();
    let mut split = vec![true];
    for (index, paragraph) in first.iter().enumerate() {
        if !paragraph.lines.is_empty() {
            active.push(index);
            split.push(!paragraph.flow.keep_with_next);
        }
    }
    if let Some(last) = split.last_mut() {
        *last = true;
    }
    let mut heights = Vec::with_capacity(columns.len());
    let mut explicit_break = false;
    for slice in measurements {
        if slice.len() != first.len() {
            return Err(invalid(
                "column tail measurements have different paragraph counts",
            ));
        }
        let mut prefix = vec![0];
        for (paragraph, source) in slice.iter().zip(first) {
            if paragraph.flow != source.flow
                || paragraph.lines.is_empty() != source.lines.is_empty()
                || paragraph.before < 0
                || paragraph.after < 0
                || paragraph.lines.iter().any(|line| line.height <= 0)
            {
                return Err(invalid("invalid or inconsistent column tail paragraph"));
            }
            if paragraph.lines.is_empty() {
                continue;
            }
            explicit_break |= paragraph.flow.break_before
                || paragraph
                    .lines
                    .iter()
                    .any(|line| line.break_before.is_some());
            let height = paragraph
                .lines
                .iter()
                .map(|line| i128::from(line.height))
                .sum::<i128>()
                + i128::from(paragraph.before)
                + i128::from(paragraph.after);
            prefix.push(prefix[prefix.len() - 1] + height);
        }
        heights.push(prefix);
    }
    if explicit_break || active.is_empty() {
        return Ok(None);
    }
    let span = i128::from(columns[0].bottom) - i128::from(top);
    let needs_pair = vec![false; split.len()];
    let Some((height, cuts)) = smallest_fit(span, |height| {
        find_cuts(height, columns.len(), &split, &needs_pair, |column| {
            &heights[column]
        })
    }) else {
        return Ok(None);
    };

    let mut lines = Vec::new();
    for (column, pair) in cuts.windows(2).enumerate() {
        let mut y = top;
        for &index in &active[pair[0]..pair[1]] {
            let paragraph = &measurements[column][index];
            y += paragraph.before;
            for (line, measured) in paragraph.lines.iter().enumerate() {
                let bottom = y + measured.height;
                lines.push(PositionedLine {
                    section: 0,
                    paragraph: index,
                    line,
                    column,
                    rect: EmuRect {
                        top: y,
                        bottom,
                        ..columns[column]
                    },
                });
                y = bottom;
            }
            y += paragraph.after;
        }
    }
    let bottom = i64::try_from(i128::from(top) + height)
        .map_err(|_| invalid("balanced column height overflow"))?;
    Ok(Some(BalancedColumnTail { bottom, lines }))
}

impl WpsDocument {
    /// Balance separately measured columns if the binary document enables
    /// balancing. See [`balance_column_tail`] for the measured tail format.
    ///
    /// # Errors
    /// Returns an error for unreadable document options or invalid measurements.
    pub fn balance_binary_column_tail(
        &self,
        setup: &PageSection,
        odd_page: bool,
        top: i64,
        measurements: &[&[MeasuredParagraph]],
    ) -> Result<Option<BalancedColumnTail>, WpsError> {
        if !self.read_binary_column_balancing()? {
            return Ok(None);
        }
        balance_column_tail(setup, odd_page, top, measurements)
    }

    /// Paginate measured binary Writer paragraphs using the document's
    /// continuous-section column balancing setting.
    ///
    /// Pair the measurements with the setups from
    /// [`Self::read_binary_page_sections`].
    ///
    /// # Errors
    /// Returns an error for an unreadable DOP or invalid layout inputs.
    pub fn paginate_binary_paragraphs(
        &self,
        sections: &[MeasuredSection<'_>],
    ) -> Result<Vec<PlannedPage>, WpsError> {
        paginate_paragraphs(sections, self.read_binary_column_balancing()?)
    }

    /// Read the inverse of the binary DOP's `fNoColumnBalance` flag.
    ///
    /// # Errors
    /// Returns an error if the declared DOP cannot be read.
    pub fn read_binary_column_balancing(&self) -> Result<bool, WpsError> {
        Ok(self.table_block(31)?.is_none_or(column_balancing))
    }
}

pub(crate) fn edit_column_balancing(doc: &mut WpsDocument, enabled: bool) -> Result<(), WpsError> {
    let block = doc.table_block_with_offset(31)?;
    let Some((offset, dop)) = block else {
        return if enabled {
            Ok(())
        } else {
            Err(WpsError::Write("missing binary DOP".into()))
        };
    };
    if column_balancing(dop) == enabled {
        return Ok(());
    }
    let mut updated = dop.to_vec();
    if compatibility_offsets(dop).next().is_none() {
        return Err(WpsError::Write(
            "missing binary DOP compatibility options".into(),
        ));
    }
    for at in compatibility_offsets(dop) {
        updated[at] = (updated[at] & !0x20) | (u8::from(!enabled) << 5);
    }
    doc.table.overwrite(offset, &updated)
}

fn column_balancing(dop: &[u8]) -> bool {
    compatibility_offsets(dop)
        .next_back()
        .is_none_or(|at| dop[at] & 0x20 == 0)
}

fn compatibility_offsets(dop: &[u8]) -> impl DoubleEndedIterator<Item = usize> {
    // Copied in DopBase, Dop95 and Dop2000 respectively.
    [(8, 2), (84, 4), (508, 32)]
        .into_iter()
        .filter_map(|(at, size)| (dop.len() >= at + size).then_some(at))
}

impl FlowCursor<'_> {
    pub(super) fn start_balanced_section(
        &mut self,
        index: usize,
        previous: &MeasuredSection<'_>,
        next: &MeasuredSection<'_>,
    ) -> Result<bool, WpsError> {
        if next.setup.start != SectionStart::Continuous {
            return Ok(false);
        }
        let odd = !self.pages.len().is_multiple_of(2);
        if page_body(previous.setup, odd)? != page_body(next.setup, odd)?
            || previous.setup.text_direction != next.setup.text_direction
        {
            return Ok(false);
        }
        let frame = self.frame();
        let Some(page) = self.pages.last_mut() else {
            return Ok(false);
        };
        let first = page.lines.partition_point(|line| line.section < index - 1);
        let (earlier, tail) = page.lines.split_at_mut(first);
        if tail.is_empty() || earlier.iter().any(|line| line.rect.bottom > frame.top) {
            return Ok(false);
        }

        let bottom = if self.columns.len() == 1 {
            self.y
        } else {
            if matches!(previous.setup.columns, PageColumns::Custom(_))
                && self.columns.iter().any(|col| {
                    i128::from(col.right) - i128::from(col.left)
                        != i128::from(frame.right) - i128::from(frame.left)
                })
            {
                return Ok(false);
            }
            let Some(balance) = Balance::new(tail, previous.paragraphs) else {
                return Ok(false);
            };
            let capacity = i128::from(frame.bottom) - i128::from(frame.top);
            let Some((height, cuts)) = balance.fit(capacity, self.columns.len()) else {
                return Ok(false);
            };
            balance.position(tail, previous.paragraphs, &self.columns, frame.top, &cuts);
            i64::try_from(i128::from(frame.top) + height)
                .map_err(|_| super::invalid("balanced column height overflow"))?
        };
        self.columns = next.setup.column_rectangles(odd)?;
        self.column = 0;
        self.y = bottom.min(self.columns[0].bottom);
        self.band_top = Some(self.y);
        self.next_number = next.setup.page_number_start.unwrap_or(self.next_number);
        Ok(true)
    }
}

fn page_body(setup: &PageSection, odd: bool) -> Result<(i64, i64, EmuRect), WpsError> {
    Ok((setup.width, setup.height, setup.body_rectangle(odd)?))
}

struct Balance {
    heights: Vec<i128>,
    split: Vec<bool>,
    needs_pair: Vec<bool>,
}

impl Balance {
    fn new(lines: &[PositionedLine], paragraphs: &[MeasuredParagraph]) -> Option<Self> {
        let mut heights = vec![0];
        let mut split = vec![true];
        let mut needs_pair = vec![false];
        let mut kept_from_previous = false;
        for (index, line) in lines.iter().enumerate() {
            let item = &paragraphs[line.paragraph];
            let measured = item.lines[line.line];
            if measured.break_before == Some(FlowBreak::Column)
                || (index != 0
                    && (measured.break_before.is_some()
                        || (line.line == 0 && item.flow.break_before)))
            {
                return None;
            }
            let next = lines.get(index + 1);
            let same_paragraph = next.is_some_and(|next| next.paragraph == line.paragraph);
            let widow = item.flow.widow_control && item.lines.len() > 1;
            let (before, after) = spacing(item, line.line);
            heights.push(
                heights[index]
                    + i128::from(before)
                    + i128::from(measured.height)
                    + i128::from(after),
            );
            split.push(if same_paragraph {
                !(item.flow.keep_lines
                    || item.flow.keep_with_next
                    || kept_from_previous
                    || (widow && (line.line == 0 || line.line + 2 == item.lines.len())))
            } else {
                next.is_none() || !item.flow.keep_with_next
            });
            needs_pair.push(
                widow
                    && (same_paragraph
                        || (index > 0 && lines[index - 1].paragraph == line.paragraph)),
            );
            if !same_paragraph {
                kept_from_previous = item.flow.keep_with_next;
            }
        }
        Some(Self {
            heights,
            split,
            needs_pair,
        })
    }

    // Find the smallest feasible common height. At each height, enumerate
    // reachable cut positions for each number of columns in reading order.
    fn fit(&self, capacity: i128, columns: usize) -> Option<(i128, Vec<usize>)> {
        smallest_fit(capacity, |height| {
            find_cuts(height, columns, &self.split, &self.needs_pair, |_| {
                &self.heights
            })
        })
    }

    fn position(
        &self,
        lines: &mut [PositionedLine],
        paragraphs: &[MeasuredParagraph],
        columns: &[EmuRect],
        top: i64,
        cuts: &[usize],
    ) {
        for (column, range) in cuts.windows(2).enumerate() {
            let mut y = top;
            for line in &mut lines[range[0]..range[1]] {
                let item = &paragraphs[line.paragraph];
                let (before, after) = spacing(item, line.line);
                y += before;
                let bottom = y + item.lines[line.line].height;
                line.column = column;
                line.rect = EmuRect {
                    top: y,
                    bottom,
                    ..columns[column]
                };
                y = bottom + after;
            }
        }
    }
}

fn smallest_fit(
    capacity: i128,
    cuts: impl Fn(i128) -> Option<Vec<usize>>,
) -> Option<(i128, Vec<usize>)> {
    cuts(capacity)?;
    let mut high = capacity;
    let mut low = 1;
    while low < high {
        let middle = low + (high - low) / 2;
        if cuts(middle).is_some() {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    Some((low, cuts(low)?))
}

fn find_cuts<'a>(
    height: i128,
    columns: usize,
    split: &[bool],
    needs_pair: &[bool],
    prefix: impl Fn(usize) -> &'a [i128],
) -> Option<Vec<usize>> {
    let end = split.len() - 1;
    let predecessor = |column, starts: &[usize], cut: usize| {
        let exclusive = cut - usize::from(needs_pair[cut]);
        let start = *starts.get(
            starts
                .partition_point(|&start| start < exclusive)
                .checked_sub(1)?,
        )?;
        let heights = prefix(column);
        (heights[cut] - heights[start] <= height).then_some(start)
    };
    let mut layers = vec![vec![0]];
    let mut fit = None;
    for column in 0..columns.min(end) {
        let reachable = (column + 1..=end)
            .filter(|&cut| split[cut] && predecessor(column, &layers[column], cut).is_some())
            .collect::<Vec<_>>();
        if reachable.is_empty() {
            break;
        }
        if reachable.last() == Some(&end) {
            fit = Some(column + 1);
        }
        layers.push(reachable);
    }
    let mut cuts = vec![end];
    let mut cut = end;
    for column in (0..fit?).rev() {
        cut = predecessor(column, &layers[column], cut)?;
        cuts.push(cut);
    }
    cuts.reverse();
    Some(cuts)
}

fn spacing(item: &MeasuredParagraph, line: usize) -> (i64, i64) {
    (
        if line == 0 { item.before } else { 0 },
        if line + 1 == item.lines.len() {
            item.after
        } else {
            0
        },
    )
}
