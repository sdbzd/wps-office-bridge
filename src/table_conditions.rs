//! Explicit ST_Cnf flags and table style precedence.

use roxmltree::Node;

use crate::{WpsError, WpsFormatError, word_xml::child};

pub(crate) const FIRST_ROW: u16 = 1 << 0;
pub(crate) const LAST_ROW: u16 = 1 << 1;
pub(crate) const FIRST_COL: u16 = 1 << 2;
pub(crate) const LAST_COL: u16 = 1 << 3;
pub(crate) const ODD_COL: u16 = 1 << 4;
pub(crate) const EVEN_COL: u16 = 1 << 5;
pub(crate) const ODD_ROW: u16 = 1 << 6;
pub(crate) const EVEN_ROW: u16 = 1 << 7;
const NE: u16 = 1 << 8;
const NW: u16 = 1 << 9;
const SE: u16 = 1 << 10;
const SW: u16 = 1 << 11;

const ATTRIBUTES: [&str; 12] = [
    "firstRow",
    "lastRow",
    "firstColumn",
    "lastColumn",
    "oddVBand",
    "evenVBand",
    "oddHBand",
    "evenHBand",
    "firstRowLastColumn",
    "firstRowFirstColumn",
    "lastRowLastColumn",
    "lastRowFirstColumn",
];

#[derive(Clone, Copy)]
pub(crate) enum Scope {
    Row,
    Cell,
    Paragraph,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Conditions {
    enabled: u16,
    explicit: u16,
}

impl Conditions {
    pub(crate) fn position(&mut self, flag: u16, enabled: bool) {
        if enabled {
            self.enabled |= flag;
        }
    }

    pub(crate) fn overlay(
        &mut self,
        properties: Option<Node<'_, '_>>,
        ns: &str,
        scope: Scope,
    ) -> Result<(), WpsError> {
        let Some(node) = properties.and_then(|p| child(p, ns, "cnfStyle")) else {
            return Ok(());
        };
        let mut named = 0u16;
        let mut wanted = 0u16;
        for (index, name) in ATTRIBUTES.iter().enumerate() {
            let Some(value) = node.attribute((ns, *name)) else {
                continue;
            };
            let bit = 1 << index;
            named |= bit;
            match value {
                "1" | "true" | "on" => wanted |= bit,
                "0" | "false" | "off" => {}
                _ => return Err(invalid("invalid cnfStyle boolean")),
            }
        }
        if named != 0 {
            // OOXML compatibility settings give named flags priority over val.
            self.set(named, wanted);
        } else if let Some(mask) = node.attribute((ns, "val")) {
            if mask.len() != ATTRIBUTES.len()
                || !mask.bytes().all(|byte| matches!(byte, b'0' | b'1'))
            {
                return Err(invalid("cnfStyle val must contain 12 binary digits"));
            }
            for (index, digit) in mask.bytes().enumerate() {
                if digit == b'1' {
                    wanted |= 1 << index;
                }
            }
            // Row/cell producers commonly write zeros for the fields they
            // leave to another scope. An asserted flag is still explicit.
            let owned = match scope {
                Scope::Row => FIRST_ROW | LAST_ROW | ODD_ROW | EVEN_ROW,
                Scope::Cell => FIRST_COL | LAST_COL | ODD_COL | EVEN_COL,
                Scope::Paragraph => (1 << ATTRIBUTES.len()) - 1,
            };
            self.set(owned | wanted, wanted);
        }
        Ok(())
    }

    pub(crate) fn active(self, flag: u16) -> bool {
        let corner = match flag {
            NW => FIRST_ROW | FIRST_COL,
            NE => FIRST_ROW | LAST_COL,
            SW => LAST_ROW | FIRST_COL,
            SE => LAST_ROW | LAST_COL,
            _ => return self.enabled & flag != 0,
        };
        if self.explicit & flag != 0 {
            self.enabled & flag != 0
        } else {
            self.enabled & corner == corner
        }
    }

    fn set(&mut self, mask: u16, wanted: u16) {
        self.explicit |= mask;
        self.enabled = (self.enabled & !mask) | wanted;
    }
}

// Later entries have higher priority in the Office table style cascade.
pub(crate) const STYLE_ORDER: [(&str, u16); 12] = [
    ("band1Horz", ODD_ROW),
    ("band2Horz", EVEN_ROW),
    ("band1Vert", ODD_COL),
    ("band2Vert", EVEN_COL),
    ("firstCol", FIRST_COL),
    ("lastCol", LAST_COL),
    ("firstRow", FIRST_ROW),
    ("lastRow", LAST_ROW),
    ("nwCell", NW),
    ("neCell", NE),
    ("swCell", SW),
    ("seCell", SE),
];

fn invalid(message: &str) -> WpsError {
    WpsFormatError::Inconsistent(message.into()).into()
}
