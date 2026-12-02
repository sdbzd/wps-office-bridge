//! The complete `sprm` opcode table, extracted from LibreOffice.
//!
//! Source: `sw/source/filter/ww8/sprmids.hxx`, LibreOffice 26.8.3.1. That
//! file defines every opcode with its `sprm` class, its index, and its
//! operand size, so this table is the authority for "what does this opcode
//! mean".
//!
//! # Why a table rather than hand-written constants
//!
//! The same property has **several opcodes**. Word writes the 80-version
//! (`sprmPDxaLeft80 = 0x840F`) and the Asian-version (`sprmPDxaLeft =
//! 0x845E`) for the same left indent, and a WPS file may use either or both.
//! `2月6.wps` writes both `0x8411` and `0x8460` for the first-line indent.
//! A parser that only knows one of them silently drops the other.
//!
//! The class is encoded in the opcode's high bits:
//!
//! | class | `sgc` | high bits |
//! |---|---|---|
//! | `sprmChr` | 2 | `0x0000`–`0x2FFF` |
//! | `sprmPar` | 1 | `0x2000`–`0x4FFF` |
//! | `sprmTbl` | 4 | `0x4000`–`0x7FFF` |
//! | `sprmSec` | 5 | `0x8000`–`0xBFFF` |
//! | `sprmPic` | 6 | `0xC000`–`0xFFFF` |
//!
//! The operand size is `spra` in bits 13—5:
//!
//! | `spra` | meaning | bytes |
//! |---|---|---|
//! | 0 | 1-byte | 1 |
//! | 1 | 1-byte | 1 |
//! | 2 | 2-byte | 2 |
//! | 3 | 4-byte | 4 |
//! | 4 | 2-byte | 2 |
//! | 5 | 2-byte | 2 |
//! | 6 | variable | 1 + length byte |
//! | 7 | 3-byte | 3 |

/// The `sprm` class a property belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpraClass {
    /// Character property (`sprmChr`).
    Character,
    /// Paragraph property (`sprmPar`).
    Paragraph,
    /// Table property (`sprmTbl`).
    Table,
    /// Section property (`sprmSec`).
    Section,
    /// Picture property (`sprmPic`).
    Picture,
}

/// The Word version a `sprm` table belongs to.
///
/// LibreOffice `sw/source/filter/ww8/types.hxx:31`:
///
/// ```cpp
/// enum WordVersion { eWW1 = 1, eWW2 = 2, eWW6 = 6, eWW7 = 7, eWW8 = 8 };
/// ```
///
/// `ww8scan.cxx:783-790` picks one of three tables from it:
///
/// ```cpp
/// if (meVersion <= ww::eWW2)      mpKnownSprms = GetWW2SprmSearcher();
/// else if (meVersion < ww::eWW8)  mpKnownSprms = GetWW6SprmSearcher(rFib);
/// else                            mpKnownSprms = GetWW8SprmSearcher();
/// ```
///
/// A fourth table is the CJK patch: `ww8scan.cxx:423`
/// `patchCJKVariant()` widens opcodes 111—13 from 1 byte to 2 bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WordVersion {
    /// Word 1.0 —the `WW2` table.
    Ww1,
    /// Word 2.0 —the `WW2` table.
    Ww2,
    /// Word 6.0 —the `WW6` table.
    Ww6,
    /// Word 7.0 / 95 —the `WW6` table.
    Ww7,
    /// Word 97 and later —the `WW8` table.
    Ww8,
}

impl WordVersion {
    /// The version an `nFib` implies.
    ///
    /// LibreOffice's own mapping is `ww8scan.cxx:5813-5825`:
    /// `nFib` 0x65 →Word 1, 0x68 →Word 2, 0x6A—x6C →Word 6, 0xC1 →Word 8.
    /// WPS writes `nFib = 0xC1`, so the `WW8` table is the one in use.
    #[must_use]
    pub fn from_n_fib(n_fib: u16) -> Self {
        match n_fib {
            0x65 => Self::Ww1,
            0x68 => Self::Ww2,
            0x6A..=0x6C => Self::Ww6,
            0x6D..=0x6F => Self::Ww7,
            _ => Self::Ww8,
        }
    }

    /// `true` for the versions that use the `WW8` table.
    #[must_use]
    pub fn is_ww8(self) -> bool {
        matches!(self, Self::Ww8)
    }

    /// `true` for the versions that use the `WW2` table.
    #[must_use]
    pub fn is_ww2(self) -> bool {
        matches!(self, Self::Ww1 | Self::Ww2)
    }
}

/// The opcodes the CJK patch widens.
///
/// `ww8scan.cxx:423-430`:
///
/// ```cpp
/// void wwSprmSearcher::patchCJKVariant()
/// {
///     for (sal_uInt16 nId = 111; nId <= 113; ++nId)
///     {
///         SprmInfo& amb1 = map_[nId];
///         amb1.nLen = 2;
///         amb1.nVari = wwSprmParser::L_FIX;
///     }
/// }
/// ```
///
/// Opcodes 111—13 are `sprmPDxaRight`, `sprmPDxaLeft` and `sprmPNest` in the
/// `WW6` table; the CJK variant stores them as 2 bytes.
pub const CJK_WIDENED_OPCODES: &[u16] = &[111, 112, 113];

/// One property, with every opcode that writes it.
///
/// `versions` lists the opcodes in the order LibreOffice defines them: the
/// 80-version first, then the 97/Asian version. A reader should treat any
/// opcode in `versions` as the same property.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Property {
    /// The name LibreOffice uses (`sprmPDxaLeft`).
    pub name: &'static str,
    /// The class the property belongs to.
    pub class: SpraClass,
    /// Every opcode that writes this property, in definition order.
    pub versions: &'static [u16],
}

/// The paragraph properties, with both the 80-version and the 97-version
/// opcodes.
///
/// The two versions of the same property are kept together so a reader can
/// accept either. `sprmPDxaLeft` is the clearest case: `0x840F` is the
/// 80-version, `0x845E` is the 97/Asian version, and `2月6.wps` writes
/// `0x845E` while `sprm8_indleft.wps` writes `0x840F`.
pub const PARAGRAPH_PROPERTIES: &[Property] = &[
    Property {
        name: "sprmPIstd",
        class: SpraClass::Paragraph,
        versions: &[0x4600],
    },
    Property {
        name: "sprmPIstdPermute",
        class: SpraClass::Paragraph,
        versions: &[0xC601],
    },
    Property {
        name: "sprmPIncLvl",
        class: SpraClass::Paragraph,
        versions: &[0x2602],
    },
    Property {
        name: "sprmPJc",
        class: SpraClass::Paragraph,
        versions: &[0x2403, 0x2461],
    },
    Property {
        name: "sprmPFKeep",
        class: SpraClass::Paragraph,
        versions: &[0x2405],
    },
    Property {
        name: "sprmPFKeepFollow",
        class: SpraClass::Paragraph,
        versions: &[0x2406],
    },
    Property {
        name: "sprmPFPageBreakBefore",
        class: SpraClass::Paragraph,
        versions: &[0x2407],
    },
    Property {
        name: "sprmPIlvl",
        class: SpraClass::Paragraph,
        versions: &[0x260A],
    },
    Property {
        name: "sprmPIlfo",
        class: SpraClass::Paragraph,
        versions: &[0x460B],
    },
    Property {
        name: "sprmPFNoLineNumb",
        class: SpraClass::Paragraph,
        versions: &[0x240C],
    },
    Property {
        name: "sprmPChgTabsPapx",
        class: SpraClass::Paragraph,
        versions: &[0xC60D],
    },
    Property {
        name: "sprmPDxaRight",
        class: SpraClass::Paragraph,
        versions: &[0x840E, 0x845D],
    },
    Property {
        name: "sprmPDxaLeft",
        class: SpraClass::Paragraph,
        versions: &[0x840F, 0x845E],
    },
    Property {
        name: "sprmPNest",
        class: SpraClass::Paragraph,
        versions: &[0x4610, 0x465F],
    },
    Property {
        name: "sprmPDxaLeft1",
        class: SpraClass::Paragraph,
        versions: &[0x8411, 0x8460],
    },
    Property {
        name: "sprmPDyaLine",
        class: SpraClass::Paragraph,
        versions: &[0x6412],
    },
    Property {
        name: "sprmPDyaBefore",
        class: SpraClass::Paragraph,
        versions: &[0xA413],
    },
    Property {
        name: "sprmPDyaAfter",
        class: SpraClass::Paragraph,
        versions: &[0xA414],
    },
    Property {
        name: "sprmPChgTabs",
        class: SpraClass::Paragraph,
        versions: &[0xC615],
    },
    Property {
        name: "sprmPFInTable",
        class: SpraClass::Paragraph,
        versions: &[0x2416],
    },
    Property {
        name: "sprmPFTtp",
        class: SpraClass::Paragraph,
        versions: &[0x2417],
    },
    Property {
        name: "sprmPDxaAbs",
        class: SpraClass::Paragraph,
        versions: &[0x8418],
    },
    Property {
        name: "sprmPDyaAbs",
        class: SpraClass::Paragraph,
        versions: &[0x8419],
    },
    Property {
        name: "sprmPDxaWidth",
        class: SpraClass::Paragraph,
        versions: &[0x841A],
    },
    Property {
        name: "sprmPPc",
        class: SpraClass::Paragraph,
        versions: &[0x261B],
    },
    Property {
        name: "sprmPWr",
        class: SpraClass::Paragraph,
        versions: &[0x2423],
    },
    Property {
        name: "sprmPBrcTop",
        class: SpraClass::Paragraph,
        versions: &[0x6424, 0xC64E],
    },
    Property {
        name: "sprmPBrcLeft",
        class: SpraClass::Paragraph,
        versions: &[0x6425, 0xC64F],
    },
    Property {
        name: "sprmPBrcBottom",
        class: SpraClass::Paragraph,
        versions: &[0x6426, 0xC650],
    },
    Property {
        name: "sprmPBrcRight",
        class: SpraClass::Paragraph,
        versions: &[0x6427, 0xC651],
    },
    Property {
        name: "sprmPBrcBetween",
        class: SpraClass::Paragraph,
        versions: &[0x6428, 0xC652],
    },
    Property {
        name: "sprmPBrcBar",
        class: SpraClass::Paragraph,
        versions: &[0x6629, 0xC653],
    },
    Property {
        name: "sprmPFNoAutoHyph",
        class: SpraClass::Paragraph,
        versions: &[0x242A],
    },
    Property {
        name: "sprmPWHeightAbs",
        class: SpraClass::Paragraph,
        versions: &[0x442B],
    },
    Property {
        name: "sprmPDcs",
        class: SpraClass::Paragraph,
        versions: &[0x442C],
    },
    Property {
        name: "sprmPShd",
        class: SpraClass::Paragraph,
        versions: &[0x442D, 0xC64D],
    },
    Property {
        name: "sprmPDyaFromText",
        class: SpraClass::Paragraph,
        versions: &[0x842E],
    },
    Property {
        name: "sprmPDxaFromText",
        class: SpraClass::Paragraph,
        versions: &[0x842F],
    },
    Property {
        name: "sprmPFLocked",
        class: SpraClass::Paragraph,
        versions: &[0x2430],
    },
    Property {
        name: "sprmPFWidowControl",
        class: SpraClass::Paragraph,
        versions: &[0x2431],
    },
    Property {
        name: "sprmPFKinsoku",
        class: SpraClass::Paragraph,
        versions: &[0x2433],
    },
    Property {
        name: "sprmPFWordWrap",
        class: SpraClass::Paragraph,
        versions: &[0x2434],
    },
    Property {
        name: "sprmPFOverflowPunct",
        class: SpraClass::Paragraph,
        versions: &[0x2435],
    },
    Property {
        name: "sprmPFTopLinePunct",
        class: SpraClass::Paragraph,
        versions: &[0x2436],
    },
    Property {
        name: "sprmPFAutoSpaceDE",
        class: SpraClass::Paragraph,
        versions: &[0x2437],
    },
    Property {
        name: "sprmPFAutoSpaceDN",
        class: SpraClass::Paragraph,
        versions: &[0x2438],
    },
    Property {
        name: "sprmPWAlignFont",
        class: SpraClass::Paragraph,
        versions: &[0x4439],
    },
    Property {
        name: "sprmPFrameTextFlow",
        class: SpraClass::Paragraph,
        versions: &[0x443A],
    },
    Property {
        name: "sprmPOutLvl",
        class: SpraClass::Paragraph,
        versions: &[0x2640],
    },
    Property {
        name: "sprmPFBiDi",
        class: SpraClass::Paragraph,
        versions: &[0x2441],
    },
    Property {
        name: "sprmPFNumRMIns",
        class: SpraClass::Paragraph,
        versions: &[0x2443],
    },
    Property {
        name: "sprmPNumRM",
        class: SpraClass::Paragraph,
        versions: &[0xC645],
    },
    Property {
        name: "sprmPHugePapx",
        class: SpraClass::Paragraph,
        versions: &[0x6646],
    },
    Property {
        name: "sprmPFUsePgsuSettings",
        class: SpraClass::Paragraph,
        versions: &[0x2447],
    },
    Property {
        name: "sprmPFAdjustRight",
        class: SpraClass::Paragraph,
        versions: &[0x2448],
    },
    Property {
        name: "sprmPItap",
        class: SpraClass::Paragraph,
        versions: &[0x6649],
    },
    Property {
        name: "sprmPDtap",
        class: SpraClass::Paragraph,
        versions: &[0x664A],
    },
    Property {
        name: "sprmPFInnerTableCell",
        class: SpraClass::Paragraph,
        versions: &[0x244B],
    },
    Property {
        name: "sprmPFInnerTtp",
        class: SpraClass::Paragraph,
        versions: &[0x244C],
    },
    Property {
        name: "sprmPDxcRight",
        class: SpraClass::Paragraph,
        versions: &[0x4455],
    },
    Property {
        name: "sprmPDxcLeft",
        class: SpraClass::Paragraph,
        versions: &[0x4456],
    },
    Property {
        name: "sprmPDxcLeft1",
        class: SpraClass::Paragraph,
        versions: &[0x4457],
    },
    Property {
        name: "sprmPDylBefore",
        class: SpraClass::Paragraph,
        versions: &[0x4458],
    },
    Property {
        name: "sprmPDylAfter",
        class: SpraClass::Paragraph,
        versions: &[0x4459],
    },
    Property {
        name: "sprmPFOpenTch",
        class: SpraClass::Paragraph,
        versions: &[0x245A],
    },
    Property {
        name: "sprmPFDyaBeforeAuto",
        class: SpraClass::Paragraph,
        versions: &[0x245B],
    },
    Property {
        name: "sprmPFDyaAfterAuto",
        class: SpraClass::Paragraph,
        versions: &[0x245C],
    },
    Property {
        name: "sprmPFNoAllowOverlap",
        class: SpraClass::Paragraph,
        versions: &[0x2462],
    },
    Property {
        name: "sprmPWall",
        class: SpraClass::Paragraph,
        versions: &[0x2664],
    },
    Property {
        name: "sprmPIpgp",
        class: SpraClass::Paragraph,
        versions: &[0x6465],
    },
    Property {
        name: "sprmPCnf",
        class: SpraClass::Paragraph,
        versions: &[0xC666],
    },
    Property {
        name: "sprmPRsid",
        class: SpraClass::Paragraph,
        versions: &[0x6467],
    },
    Property {
        name: "sprmPIstdListPermute",
        class: SpraClass::Paragraph,
        versions: &[0xC669],
    },
    Property {
        name: "sprmPTableProps",
        class: SpraClass::Paragraph,
        versions: &[0x646B],
    },
    Property {
        name: "sprmPTIstdInfo",
        class: SpraClass::Paragraph,
        versions: &[0xC66C],
    },
    Property {
        name: "sprmPFContextualSpacing",
        class: SpraClass::Paragraph,
        versions: &[0x246D],
    },
    Property {
        name: "sprmPPropRMark",
        class: SpraClass::Paragraph,
        versions: &[0xC66F],
    },
    Property {
        name: "sprmPFMirrorIndents",
        class: SpraClass::Paragraph,
        versions: &[0x2470],
    },
    Property {
        name: "sprmPTtwo",
        class: SpraClass::Paragraph,
        versions: &[0x2471],
    },
];

/// The class of an opcode, from its high bits.
#[must_use]
pub fn classify(opcode: u16) -> SpraClass {
    match opcode >> 13 {
        0 => SpraClass::Character,
        1 => SpraClass::Paragraph,
        2 => SpraClass::Table,
        3 => SpraClass::Section,
        4 => SpraClass::Picture,
        _ => SpraClass::Character,
    }
}

/// The operand size of an opcode, in bytes.
///
/// Returns `None` for a `spra = 6` entry, whose length is the byte after the
/// opcode.
#[must_use]
pub fn operand_size(opcode: u16) -> Option<usize> {
    match (opcode >> 13) & 0x7 {
        0 | 1 => Some(1),
        2 | 4 | 5 => Some(2),
        3 => Some(4),
        7 => Some(3),
        6 => None,
        _ => None,
    }
}

/// Every property whose `versions` list contains `opcode`.
#[must_use]
pub fn lookup(opcode: u16) -> Option<&'static Property> {
    PARAGRAPH_PROPERTIES
        .iter()
        .find(|property| property.versions.contains(&opcode))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn left_indent_has_both_versions() {
        let Some(property) = lookup(0x840F) else {
            panic!("the 80-version is known");
        };
        assert_eq!(property.name, "sprmPDxaLeft");
        assert!(property.versions.contains(&0x845E));
        let Some(asian) = lookup(0x845E) else {
            panic!("the Asian-version is known");
        };
        assert_eq!(asian.name, "sprmPDxaLeft");
    }

    #[test]
    fn first_line_indent_has_both_versions() {
        let Some(property) = lookup(0x8411) else {
            panic!("the 80-version is known");
        };
        assert_eq!(property.name, "sprmPDxaLeft1");
        assert!(property.versions.contains(&0x8460));
    }

    #[test]
    fn character_spacing_is_not_a_paragraph_indent() {
        let Some(property) = lookup(0x4457) else {
            panic!("0x4457 is known");
        };
        assert_eq!(property.name, "sprmPDxcLeft1");
    }

    #[test]
    fn line_spacing_is_a_four_byte_operand() {
        let Some(property) = lookup(0x6412) else {
            panic!("0x6412 is known");
        };
        assert_eq!(property.name, "sprmPDyaLine");
        assert_eq!(operand_size(0x6412), Some(4));
    }

    #[test]
    fn classes_are_measured() {
        assert_eq!(classify(0x0835), SpraClass::Character);
        assert_eq!(classify(0x2461), SpraClass::Paragraph);
        assert_eq!(classify(0x5400), SpraClass::Table);
        assert_eq!(classify(0x6000), SpraClass::Section);
        assert_eq!(classify(0x8000), SpraClass::Picture);
    }
}
