//! How much the additions may read and keep in one checkout, so that no change makes them take hours or fill the memory.
//! It counts what they do and not the time, so each run on the same files ends at the same place.

use std::cell::Cell;

/// About one nanosecond each on a common runner. 200 MB of ordinary source need about half of it.
pub(crate) const WORK: usize = 45_000_000_000;
/// Bytes.
pub(crate) const KEPT: usize = 700_000_000;

pub(crate) struct Budget {
    work: Cell<usize>,
    kept: Cell<usize>,
    /// Whether something did not fit. Then nothing fits any more, so a caller can leave out the answer and end at the next one.
    spent: Cell<bool>,
}

impl Budget {
    pub fn new(work: usize, kept: usize) -> Self {
        Self { work: Cell::new(work), kept: Cell::new(kept), spent: Cell::new(false) }
    }

    fn take(&self, from: &Cell<usize>, amount: usize) -> Option<()> {
        let left = from.get().checked_sub(amount);
        self.spent.set(self.spent.get() || left.is_none());
        from.set(left?);
        (!self.spent.get()).then_some(())
    }

    pub fn work(&self, amount: usize) -> Option<()> {
        self.take(&self.work, amount)
    }

    pub fn keep(&self, bytes: usize) -> Option<()> {
        self.take(&self.kept, bytes)
    }

    /// Give back what `keep` took.
    pub fn free(&self, bytes: usize) {
        self.kept.set(self.kept.get() + bytes);
    }
}
