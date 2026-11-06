//! A set of request IDs kept as runs, for the consumers of a backend's telemetry.
//!
//! Leaf module: it depends on nothing in the crate.

/// A set of `u64` IDs kept as runs of consecutive ones, so a backend that numbers its requests
/// one after another costs one entry however many it has served. Gaps stay gaps: an ID that
/// has not been seen is not in the set because a later one was.
#[derive(Clone, Debug, Default)]
pub(crate) struct IdRanges {
    /// Ascending, apart from one another: inclusive `(first, last)`.
    runs: Vec<(u64, u64)>,
}

impl IdRanges {
    /// The index of the first run that ends at or after `id`.
    fn run_at_or_after(&self, id: u64) -> usize {
        self.runs.partition_point(|(_, last)| *last < id)
    }

    pub(crate) fn contains(&self, id: u64) -> bool {
        self.runs
            .get(self.run_at_or_after(id))
            .is_some_and(|(first, _)| *first <= id)
    }

    /// Adds `id`; false when it was in the set already.
    pub(crate) fn insert(&mut self, id: u64) -> bool {
        let index = self.run_at_or_after(id);
        if self.runs.get(index).is_some_and(|(first, _)| *first <= id) {
            return false;
        }
        let joins_previous = index > 0 && self.runs[index - 1].1.checked_add(1) == Some(id);
        let joins_next = self
            .runs
            .get(index)
            .is_some_and(|(first, _)| id.checked_add(1) == Some(*first));
        match (joins_previous, joins_next) {
            (true, true) => {
                self.runs[index - 1].1 = self.runs[index].1;
                self.runs.remove(index);
            }
            (true, false) => self.runs[index - 1].1 = id,
            (false, true) => self.runs[index].0 = id,
            (false, false) => self.runs.insert(index, (id, id)),
        }
        true
    }

    #[cfg(test)]
    pub(crate) fn runs(&self) -> &[(u64, u64)] {
        &self.runs
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn id_ranges_insert_like_both_former_copies() {
        // `active_energy` and `performance` each kept the IDs they had seen as runs of consecutive
        // IDs; the copies differed only in what `insert` returned (nothing, and whether the ID
        // was new), so the one set returns that and the first copy's caller ignores it.
        let mut ranges = IdRanges::default();
        assert!(!ranges.contains(5));
        assert!(ranges.insert(5), "a new ID is reported as new");
        assert!(!ranges.insert(5), "a seen ID is not");
        assert_eq!(ranges.runs().len(), 1);
        assert!(ranges.insert(7));
        assert_eq!(ranges.runs().len(), 2, "a gap stays a gap");
        assert!(ranges.insert(6));
        assert_eq!(ranges.runs().len(), 1, "filling the gap joins both runs");
        assert!(ranges.insert(4), "a run grows downwards");
        assert!(ranges.insert(8), "and upwards");
        assert_eq!(ranges.runs().len(), 1);
        assert!((4..=8).all(|id| ranges.contains(id)));
        assert!(!ranges.contains(3) && !ranges.contains(9));

        // The ends of the ID space have no neighbour beyond them to join.
        let mut edges = IdRanges::default();
        assert!(edges.insert(u64::MAX));
        assert!(edges.insert(0));
        assert_eq!(edges.runs().len(), 2);
        assert!(edges.insert(u64::MAX - 1));
        assert!(edges.insert(1));
        assert_eq!(edges.runs().len(), 2);
        assert!(edges.contains(u64::MAX) && edges.contains(1) && !edges.contains(2));
    }

    #[test]
    fn id_ranges_agree_with_a_plain_set_over_scrambled_inserts() {
        let mut ranges = IdRanges::default();
        let mut model = BTreeSet::new();
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        for _ in 0..400 {
            // A small multiplicative scramble keeps the sequence repeatable without a dependency.
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            let id = (state >> 33) % 96;
            assert_eq!(ranges.insert(id), model.insert(id), "inserting {id}");
        }
        for id in 0..100 {
            assert_eq!(ranges.contains(id), model.contains(&id), "looking up {id}");
        }
        let runs = (0..100)
            .filter(|id| model.contains(id) && !model.contains(&(id.wrapping_sub(1))))
            .count();
        assert_eq!(ranges.runs().len(), runs, "the runs are the maximal ones");
    }
}
