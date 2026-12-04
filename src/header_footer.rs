//! Section header and footer selection shared by the two Writer formats.

/// Independent header and footer slots, in MS-DOC story order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderFooterSlot {
    /// Header for even pages.
    EvenHeader,
    /// Header for odd pages and the default for all pages.
    DefaultHeader,
    /// Footer for even pages.
    EvenFooter,
    /// Footer for odd pages and the default for all pages.
    DefaultFooter,
    /// Header for the first page of a section.
    FirstHeader,
    /// Footer for the first page of a section.
    FirstFooter,
}

impl HeaderFooterSlot {
    pub(crate) const ALL: [Self; 6] = [
        Self::EvenHeader,
        Self::DefaultHeader,
        Self::EvenFooter,
        Self::DefaultFooter,
        Self::FirstHeader,
        Self::FirstFooter,
    ];

    pub(crate) fn index(self) -> usize {
        self as usize
    }
}

/// Stored and inherited header and footer stories for one section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SectionHeaders<T> {
    /// Whether the section uses separate first-page stories.
    pub different_first_page: bool,
    /// Whether the document uses separate even-page stories.
    pub different_even_pages: bool,
    pub(crate) declared: [Option<T>; 6],
    pub(crate) effective: [Option<T>; 6],
}

impl<T> SectionHeaders<T> {
    /// Look up a story explicitly assigned to this section.
    #[must_use]
    pub fn declared(&self, slot: HeaderFooterSlot) -> Option<&T> {
        self.declared[slot.index()].as_ref()
    }

    /// Look up a story after inheriting the same slot from previous sections.
    #[must_use]
    pub fn effective(&self, slot: HeaderFooterSlot) -> Option<&T> {
        self.effective[slot.index()].as_ref()
    }

    /// Return the header and footer for a page. The layout engine supplies
    /// section-first status and effective page-number parity.
    #[must_use]
    pub fn for_page(&self, first: bool, even: bool) -> (Option<&T>, Option<&T>) {
        let (header, footer) = self.slots_for_page(first, even);
        (self.effective(header), self.effective(footer))
    }

    pub(crate) fn slots_for_page(
        &self,
        first: bool,
        even: bool,
    ) -> (HeaderFooterSlot, HeaderFooterSlot) {
        use HeaderFooterSlot::{
            DefaultFooter, DefaultHeader, EvenFooter, EvenHeader, FirstFooter, FirstHeader,
        };
        if first && self.different_first_page {
            (FirstHeader, FirstFooter)
        } else if even && self.different_even_pages {
            (EvenHeader, EvenFooter)
        } else {
            (DefaultHeader, DefaultFooter)
        }
    }
}

impl<T: Clone> SectionHeaders<T> {
    pub(crate) fn new(
        first: bool,
        even: bool,
        declared: [Option<T>; 6],
        previous: Option<&Self>,
    ) -> Self {
        let effective = std::array::from_fn(|index| {
            declared[index]
                .clone()
                .or_else(|| previous.and_then(|section| section.effective[index].clone()))
        });
        Self {
            different_first_page: first,
            different_even_pages: even,
            declared,
            effective,
        }
    }
}
