use std::{collections::BTreeMap, ops::Range};

use super::super::{EmuRect, PageFlow, PageSection, WpsDocument, WpsError, invalid};

/// Source and paragraph rules for one paragraph in a section tail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnTailParagraph {
    /// Nonempty source UTF-16 range, including the final paragraph mark when present.
    pub source: Range<u32>,
    pub flow: PageFlow,
    pub before: i64,
    pub after: i64,
    /// Set when the range contains a source page or column break.
    pub has_manual_break: bool,
}

/// The next line measured at a given width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColumnTailLine {
    /// Exclusive UTF-16 end. Must advance from the requested start.
    pub end: u32,
    pub height: i64,
}

/// A measured line in the balanced section tail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionedSourceLine {
    pub paragraph: usize,
    pub source: Range<u32>,
    pub column: usize,
    pub rect: EmuRect,
}

/// The visible lines and continuation height of a section tail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BalancedSourceTail {
    pub bottom: i64,
    pub lines: Vec<PositionedSourceLine>,
}

/// Balance a section tail, including paragraphs split across unequal columns.
///
/// The caller selects the tail. For each requested paragraph, source suffix,
/// and column width, return the next legal shaped line. The solver measures
/// from the same source CP at a column transition. Keep rules and widow/orphan
/// control restrict those transitions. The callback must include any
/// paragraph terminator in the final line's consumed range and consistently
/// return the same measurement for the same inputs.
///
/// Returns no plan when explicit breaks are present or no partition fits.
///
/// # Errors
/// Returns an error for invalid geometry or source ranges, an invalid line,
/// or an error from the measurement callback.
pub fn balance_source_column_tail(
    setup: &PageSection,
    odd_page: bool,
    top: i64,
    paragraphs: &[ColumnTailParagraph],
    measure: impl FnMut(usize, Range<u32>, i64) -> Result<ColumnTailLine, WpsError>,
) -> Result<Option<BalancedSourceTail>, WpsError> {
    setup.require_horizontal_flow()?;
    let columns = setup.column_rectangles(odd_page)?;
    if top < columns[0].top || top > columns[0].bottom {
        return Err(invalid("invalid source column tail geometry"));
    }
    if paragraphs
        .iter()
        .any(|p| p.source.is_empty() || p.before < 0 || p.after < 0)
        || paragraphs
            .windows(2)
            .any(|pair| pair[0].source.end > pair[1].source.start)
    {
        return Err(invalid("invalid source column tail paragraphs"));
    }
    if paragraphs.is_empty()
        || paragraphs
            .iter()
            .any(|p| p.has_manual_break || p.flow.break_before)
    {
        return Ok(None);
    }
    let mut solver = TailSolver {
        paragraphs,
        columns: &columns,
        cache: BTreeMap::new(),
        measure,
    };
    let mut high = i128::from(columns[0].bottom) - i128::from(top);
    let Some(mut cuts) = solver.cuts(high)? else {
        return Ok(None);
    };
    let mut low = 1;
    while low < high {
        let middle = low + (high - low) / 2;
        if let Some(candidate) = solver.cuts(middle)? {
            high = middle;
            cuts = candidate;
        } else {
            low = middle + 1;
        }
    }
    solver.place(top, high, &cuts).map(Some)
}

impl WpsDocument {
    /// Balance a source tail when binary column balancing is enabled.
    ///
    /// # Errors
    /// Returns an error for unreadable document options or invalid measurements.
    pub fn balance_binary_source_column_tail(
        &self,
        setup: &PageSection,
        odd_page: bool,
        top: i64,
        paragraphs: &[ColumnTailParagraph],
        measure: impl FnMut(usize, Range<u32>, i64) -> Result<ColumnTailLine, WpsError>,
    ) -> Result<Option<BalancedSourceTail>, WpsError> {
        if !self.read_binary_column_balancing()? {
            return Ok(None);
        }
        balance_source_column_tail(setup, odd_page, top, paragraphs, measure)
    }
}

type SourcePosition = (usize, u32);

struct TailSolver<'a, M> {
    paragraphs: &'a [ColumnTailParagraph],
    columns: &'a [EmuRect],
    cache: BTreeMap<(SourcePosition, i64), ColumnTailLine>,
    measure: M,
}

impl<M: FnMut(usize, Range<u32>, i64) -> Result<ColumnTailLine, WpsError>> TailSolver<'_, M> {
    fn line(
        &mut self,
        position: SourcePosition,
        column: usize,
    ) -> Result<ColumnTailLine, WpsError> {
        let (index, cp) = position;
        let frame = self.columns[column];
        let width = frame.right.saturating_sub(frame.left);
        if let Some(&line) = self.cache.get(&(position, width)) {
            return Ok(line);
        }
        let end = self.paragraphs[index].source.end;
        let line = (self.measure)(index, cp..end, width)?;
        if line.end <= cp || line.end > end || line.height <= 0 {
            return Err(invalid("invalid line returned for source column tail"));
        }
        self.cache.insert((position, width), line);
        Ok(line)
    }

    fn paragraph_start(&self, index: usize) -> SourcePosition {
        (
            index,
            self.paragraphs.get(index).map_or(0, |p| p.source.start),
        )
    }

    fn cuts(&mut self, height: i128) -> Result<Option<Vec<SourcePosition>>, WpsError> {
        let first = self.paragraph_start(0);
        let end = self.paragraph_start(self.paragraphs.len());
        let mut layers = vec![BTreeMap::from([(first, first)])];
        let mut fit = None;
        for column in 0..self.columns.len() {
            let mut reachable = BTreeMap::new();
            for &start in layers[column].keys() {
                let mut pos = start;
                let mut used = 0;
                let mut fragment_lines = 0;
                while pos != end {
                    let (index, cp) = pos;
                    let p = &self.paragraphs[index];
                    let line = self.line(pos, column)?;
                    let starts_paragraph = cp == p.source.start;
                    let finishes_paragraph = line.end == p.source.end;
                    used += i128::from(line.height)
                        + if starts_paragraph {
                            i128::from(p.before)
                        } else {
                            0
                        }
                        + if finishes_paragraph {
                            i128::from(p.after)
                        } else {
                            0
                        };
                    if used > height {
                        break;
                    }
                    fragment_lines += 1;
                    let split_start = start.0 == index && start.1 != p.source.start;
                    let widow = p.flow.widow_control && fragment_lines < 2;
                    if finishes_paragraph {
                        if split_start && widow {
                            break;
                        }
                        pos = self.paragraph_start(index + 1);
                        if !p.flow.keep_with_next || pos == end {
                            reachable.insert(pos, start);
                        }
                        fragment_lines = 0;
                    } else {
                        pos = (index, line.end);
                        let kept_from_previous =
                            index > 0 && self.paragraphs[index - 1].flow.keep_with_next;
                        if !(p.flow.keep_lines
                            || p.flow.keep_with_next
                            || kept_from_previous
                            || widow)
                        {
                            reachable.insert(pos, start);
                        }
                    }
                }
            }
            if reachable.is_empty() {
                break;
            }
            if reachable.contains_key(&end) {
                fit = Some(column + 1);
            }
            layers.push(reachable);
        }
        let Some(last) = fit else { return Ok(None) };
        let mut cuts = vec![end];
        let mut pos = end;
        for column in (1..=last).rev() {
            pos = layers[column][&pos];
            cuts.push(pos);
        }
        cuts.reverse();
        Ok(Some(cuts))
    }

    fn place(
        &mut self,
        top: i64,
        height: i128,
        cuts: &[SourcePosition],
    ) -> Result<BalancedSourceTail, WpsError> {
        let mut lines = Vec::new();
        for (column, cut) in cuts.windows(2).enumerate() {
            let mut pos = cut[0];
            let mut y = top;
            while pos != cut[1] {
                let (index, cp) = pos;
                let p = &self.paragraphs[index];
                let line = self.line(pos, column)?;
                if cp == p.source.start {
                    y += p.before;
                }
                let bottom = y + line.height;
                lines.push(PositionedSourceLine {
                    paragraph: index,
                    source: cp..line.end,
                    column,
                    rect: EmuRect {
                        top: y,
                        bottom,
                        ..self.columns[column]
                    },
                });
                y = bottom;
                pos = if line.end == p.source.end {
                    y += p.after;
                    self.paragraph_start(index + 1)
                } else {
                    (index, line.end)
                };
            }
        }
        let bottom = i64::try_from(i128::from(top) + height)
            .map_err(|_| invalid("balanced source column height overflow"))?;
        Ok(BalancedSourceTail { bottom, lines })
    }
}
