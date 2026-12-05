//! Story-scoped list counters for the binary Writer format.

use std::collections::{HashMap, HashSet};

use crate::list_label::{ListSuffix, format_number};
use crate::{BinaryFormatting, BinaryListLevel, BinaryListSelection, BinaryNumbering, WpsError};

/// Number and label for a binary Writer paragraph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryListLabel<'a> {
    /// The resolved instance, level and label formatting.
    pub selection: BinaryListSelection<'a>,
    /// Current count. Bullet and unnumbered levels have no count.
    pub number: Option<i64>,
    /// Label text before the suffix. None means an unsupported format or
    /// invalid placeholder. Bullet glyphs retain their stored Unicode values.
    pub text: Option<String>,
    pub suffix: Option<ListSuffix>,
}

/// A streaming counter tied to a binary document's numbering definitions.
pub struct BinaryListCounter<'a> {
    numbering: &'a BinaryNumbering,
    lists: HashMap<i32, ListState>,
}

#[derive(Default)]
struct ListState {
    levels: [[CountRun; 9]; 9],
    seen: HashSet<(u16, u8)>,
    recent: [Option<Symbol>; 9],
}

#[derive(Default, Clone, Copy)]
struct CountRun {
    count: i64,
    override_start: Option<i32>,
}

#[derive(Clone, Copy)]
struct Symbol {
    format: u8,
    number: i64,
}

impl BinaryNumbering {
    /// Start a counter for one story or valid selection. Feed its paragraphs
    /// once each in UTF-16 document order, beginning at the start of the story.
    #[must_use]
    pub fn counter(&self) -> BinaryListCounter<'_> {
        BinaryListCounter {
            numbering: self,
            lists: HashMap::new(),
        }
    }
}

impl<'a> BinaryListCounter<'a> {
    /// Feed the next paragraph and resolve its label. Different instances of
    /// the same list share counts until a level restart or start override.
    ///
    /// # Errors
    /// Returns the errors from [`BinaryNumbering::resolve`] for invalid
    /// selectors or absent list levels. Such paragraphs leave state unchanged.
    pub fn push(
        &mut self,
        paragraph: &BinaryFormatting,
    ) -> Result<Option<BinaryListLabel<'a>>, WpsError> {
        let Some(selection) = self.numbering.resolve(paragraph)? else {
            return Ok(None);
        };
        let state = self.lists.entry(selection.list_id).or_default();
        let label = state.advance(self.numbering, selection);
        Ok(Some(label))
    }
}

impl ListState {
    fn advance<'a>(
        &mut self,
        numbering: &BinaryNumbering,
        selection: BinaryListSelection<'a>,
    ) -> BinaryListLabel<'a> {
        let level = selection.level;
        let index = usize::from(selection.level_index);
        let format = level.number_format;
        // Keep a count per possible restart boundary because later instances
        // of the same list can override the boundary of an existing level.
        for deeper in &mut self.levels[index + 1..] {
            deeper[index + 1..].fill(CountRun::default());
        }
        self.seed_ancestors(numbering, selection.instance, index);
        let first_use = self
            .seen
            .insert((selection.instance, selection.level_index));
        let override_start = selection.start_override.filter(|_| first_use);
        for run in &mut self.levels[index] {
            if let Some(start) = override_start {
                *run = CountRun {
                    count: 1,
                    override_start: Some(start),
                };
            } else {
                run.count = run.count.saturating_add(1);
            }
        }
        let run = self.levels[index][restart_limit(level, index)];
        self.recent[index] = run.symbol(level);
        let number = self.recent[index].map(|symbol| symbol.number);
        let text = match format {
            0xff => Some(String::new()),
            0x17 => String::from_utf16(&level.template).ok(),
            _ => self.label_text(&selection),
        };
        let suffix = match level.suffix {
            0 => Some(ListSuffix::Tab),
            1 => Some(ListSuffix::Space),
            2 => Some(ListSuffix::Nothing),
            _ => None,
        };
        BinaryListLabel {
            selection,
            number,
            text,
            suffix,
        }
    }

    fn seed_ancestors(&mut self, numbering: &BinaryNumbering, instance: u16, index: usize) {
        for ancestor in 0..index {
            let Some((level, start)) = numbering.level_for(instance, ancestor) else {
                continue;
            };
            let runs = &mut self.levels[ancestor];
            let limit = restart_limit(level, ancestor);
            if runs[limit].count != 0 {
                continue;
            }
            // In a jump to a deeper level the Writer renderer assigns a
            // start value to the skipped ancestors in the displayed label.
            let first_use = self.seen.insert((instance, ancestor as u8));
            for run in runs.iter_mut().filter(|run| run.count == 0) {
                *run = CountRun {
                    count: 1,
                    override_start: start.filter(|_| first_use),
                };
            }
            self.recent[ancestor] = runs[limit].symbol(level);
        }
    }

    fn label_text(&self, selection: &BinaryListSelection<'_>) -> Option<String> {
        let mut text = String::new();
        let mut cursor = 0;
        let level = selection.level;
        for &offset in &level.number_offsets {
            let pos = usize::from(offset).checked_sub(1)?;
            text.push_str(&String::from_utf16(level.template.get(cursor..pos)?).ok()?);
            let referenced = usize::from(*level.template.get(pos)?);
            if referenced > usize::from(selection.level_index) {
                return None;
            }
            if let Some(symbol) = self.recent[referenced] {
                let code = if level.legal && symbol.format != 0x16 {
                    0
                } else {
                    symbol.format
                };
                text.push_str(&format_number(formatted_code(code)?, symbol.number)?);
            }
            cursor = pos + 1;
        }
        text.push_str(&String::from_utf16(level.template.get(cursor..)?).ok()?);
        Some(text)
    }
}

impl CountRun {
    fn symbol(self, level: &BinaryListLevel) -> Option<Symbol> {
        let format = level.number_format;
        (!matches!(format, 0x17 | 0xff)).then(|| Symbol {
            number: i64::from(self.override_start.unwrap_or(level.start_at))
                .saturating_add(self.count - 1),
            format,
        })
    }
}

fn restart_limit(level: &BinaryListLevel, index: usize) -> usize {
    level.restart_limit.map_or(index, usize::from).min(index)
}

pub(crate) fn formatted_code(code: u8) -> Option<&'static str> {
    Some(match code {
        0x00 | 0x28 => "decimal",
        0x01 => "upperRoman",
        0x02 => "lowerRoman",
        0x03 => "upperLetter",
        0x04 => "lowerLetter",
        0x0e => "decimalFullWidth",
        0x12 => "decimalEnclosedCircle",
        0x16 => "decimalZero",
        0x1a => "decimalEnclosedFullstop",
        0x1b => "decimalEnclosedParen",
        0x1c => "decimalEnclosedCircleChinese",
        0x22 => "ideographLegalTraditional",
        0x25 => "chineseCounting",
        0x26 => "chineseLegalSimplified",
        0x27 => "chineseCountingThousand",
        0x39 => "numberInDash",
        _ => return None,
    })
}
