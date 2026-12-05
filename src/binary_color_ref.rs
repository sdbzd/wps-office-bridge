//! Shared binary COLORREF decoding.

/// A color stored as a binary COLORREF.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryColorRef {
    /// Automatic color selected by the consumer.
    Automatic,
    /// Red, green, and blue, in that order.
    Rgb([u8; 3]),
    /// An unrecognized stored COLORREF, preserved instead of guessing.
    Other(u32),
}

impl BinaryColorRef {
    pub(crate) fn from_bytes(bytes: [u8; 4]) -> Self {
        let [r, g, b, flags] = bytes;
        match flags {
            0 => Self::Rgb([r, g, b]),
            255 => Self::Automatic,
            _ => Self::Other(u32::from_le_bytes(bytes)),
        }
    }
}

/// Backwards-compatible name for a color stored in a border record.
pub use BinaryColorRef as BinaryBorderColor;
