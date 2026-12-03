use super::{
    EmuRect, FlowBreak, FlowCursor, MeasuredParagraph, MeasuredSection, PageColumns, PageSection,
    PlannedPage, PositionedLine, SectionStart, WpsDocument, WpsError, paginate_paragraphs,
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

impl WpsDocument {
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
    let mut setup = setup.clone();
    setup.columns = PageColumns::Equal { count: 1, space: 0 };
    Ok((setup.width, setup.height, setup.column_rectangles(odd)?[0]))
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
        self.cuts(capacity, columns)?;
        let mut high = capacity;
        let mut low = 1;
        while low < high {
            let middle = low + (high - low) / 2;
            if self.cuts(middle, columns).is_some() {
                high = middle;
            } else {
                low = middle + 1;
            }
        }
        Some((low, self.cuts(low, columns)?))
    }

    fn cuts(&self, height: i128, columns: usize) -> Option<Vec<usize>> {
        let end = self.heights.len() - 1;
        let mut layers = vec![vec![0]];
        let mut fit = None;
        for count in 1..=columns.min(end) {
            let last = &layers[count - 1];
            let reachable = (count..=end)
                .filter(|&cut| self.split[cut] && self.predecessor(last, cut, height).is_some())
                .collect::<Vec<_>>();
            if reachable.is_empty() {
                break;
            }
            if reachable.last() == Some(&end) {
                fit = Some(count);
            }
            layers.push(reachable);
        }
        let mut cuts = vec![end];
        let mut cut = end;
        for count in (0..fit?).rev() {
            cut = self.predecessor(&layers[count], cut, height)?;
            cuts.push(cut);
        }
        cuts.reverse();
        Some(cuts)
    }

    fn predecessor(&self, starts: &[usize], cut: usize, height: i128) -> Option<usize> {
        let exclusive = cut - usize::from(self.needs_pair[cut]);
        let start = *starts.get(
            starts
                .partition_point(|&start| start < exclusive)
                .checked_sub(1)?,
        )?;
        (self.heights[cut] - self.heights[start] <= height).then_some(start)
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
