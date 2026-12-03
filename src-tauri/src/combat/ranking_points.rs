//! Your ranking points: the Abyss's ranked figure that a kill earns and a
//! death to a player costs (GuildHub's own, not upstream's).
//!
//! The game sends the new total as it changes (`73 E2`: a `00`, then the
//! total as a u64) and has the same figure in your self record (`33 36`),
//! sent at every zone load. Each change of the total is told with its
//! difference: + for a kill, - for a death. The first total after a start,
//! and the first after a character switch (a self record of another
//! character), only set where the next change counts from.
//!
//! The layout is as mgauna-ar/aion2-combat-meter (MIT) found it, checked on
//! their captures against the self record's figure (2026-12-03); not seen
//! in our own captures yet.

use std::collections::VecDeque;

/// The most a total is believed to hold: theirs ran up to 2,562,734.
pub const MAX_TOTAL: u64 = 1_000_000_000;
/// The most one change is told as one: a bigger jump is another
/// character's total, not a kill or a death.
const MAX_CHANGE: u64 = 100_000;
/// Changes kept for the feed.
const MAX_CHANGES: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change {
    /// When (unix ms).
    pub at: i64,
    /// The difference: + gained, - lost.
    pub change: i64,
    /// The total after it.
    pub total: u64,
}

#[derive(Default)]
pub struct RankingPoints {
    /// The total as last seen, and whose (the self record's name; None from `73 E2`).
    total: Option<u64>,
    owner: Option<String>,
    changes: VecDeque<Change>,
}

impl RankingPoints {
    /// The total in your self record (`owner`: the character's name): a
    /// baseline. Another character's starts afresh; your own, the same as
    /// the last `73 E2` or a change missed (a zone load after one), is told
    /// as a change when it differs.
    pub fn self_record(&mut self, owner: &str, total: u64, at: i64) {
        if self.owner.as_deref().is_some_and(|o| o != owner) {
            self.total = None;
        }
        self.owner = Some(owner.to_string());
        self.update(total, at);
    }

    /// The total the game just sent (`73 E2`).
    pub fn total_sent(&mut self, total: u64, at: i64) {
        self.update(total, at);
    }

    fn update(&mut self, total: u64, at: i64) {
        let before = self.total.replace(total);
        let Some(before) = before else { return };
        if before == total || before.abs_diff(total) > MAX_CHANGE {
            return;
        }
        let change = total as i64 - before as i64;
        self.changes.push_back(Change { at, change, total });
        while self.changes.len() > MAX_CHANGES {
            self.changes.pop_front();
        }
    }

    /// The total as last seen.
    pub fn total(&self) -> Option<u64> {
        self.total
    }

    /// The changes kept, oldest first.
    pub fn changes(&self) -> Vec<Change> {
        self.changes.iter().copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_total_is_a_baseline_and_changes_are_told() {
        let mut rp = RankingPoints::default();
        rp.total_sent(2_000, 1_000);
        assert!(rp.changes().is_empty());
        rp.total_sent(2_085, 2_000);
        rp.total_sent(1_965, 3_000);
        rp.total_sent(1_965, 4_000);
        assert_eq!(
            rp.changes(),
            vec![Change { at: 2_000, change: 85, total: 2_085 }, Change { at: 3_000, change: -120, total: 1_965 }]
        );
        assert_eq!(rp.total(), Some(1_965));
    }

    #[test]
    fn another_characters_self_record_starts_afresh() {
        let mut rp = RankingPoints::default();
        rp.self_record("Bradcrit", 50_000, 1_000);
        rp.total_sent(50_100, 2_000);
        // An alt with 50,050: no change of -50.
        rp.self_record("Nully", 50_050, 3_000);
        rp.total_sent(50_060, 4_000);
        let changes: Vec<_> = rp.changes().iter().map(|c| c.change).collect();
        assert_eq!(changes, vec![100, 10]);
    }

    #[test]
    fn a_far_jump_is_no_change() {
        let mut rp = RankingPoints::default();
        rp.total_sent(10, 1_000);
        rp.total_sent(10 + MAX_CHANGE + 1, 2_000);
        rp.total_sent(10 + MAX_CHANGE + 6, 3_000);
        let changes: Vec<_> = rp.changes().iter().map(|c| c.change).collect();
        assert_eq!(changes, vec![5]);
    }
}
