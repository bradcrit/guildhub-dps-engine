//! Your last skills and what each one use of them did — for GuildHub
//! Companion's skill feed: a line per use, its damage adding up as its hits
//! land, the next skill's line above it.
//!
//! A use is told by its `02 38` (`capture::skill_casts`): in our capture of
//! 2026-12-07 (a Gladiator's, 641 casts and 331 hits) a skill's hits carry
//! the very id of their cast, two of them 150 ms apart, at times after the
//! next skill's cast already. So a hit goes to its own skill's latest use,
//! whatever was used since, and a skill used twice in a row has two lines.
//!
//! What isn't a skill you pressed is marked `proc`, for the Companion to leave
//! out: Theostones, the passives (a class's skills 70 to 80) and the echo of
//! a buff (Wave Armor's 11410008, cast on yourself with each of its hits).

use std::collections::{HashMap, VecDeque};

use crate::capture::skill_casts::base_skill;

/// Lines kept, the newest; the Companion shows fewer.
const LINES: usize = 12;
/// A hit this long after its line's last one, without a new cast, starts a
/// line of its own.
const MERGE_MS: i64 = 3_000;
/// Basic attacks in a row are one line while they follow each other like this.
const BASIC_MERGE_MS: i64 = 2_500;
/// A hit this long after its skill's cast, or the cast's last hit, isn't that
/// cast's anymore. Long: a damage over time's first tick comes late.
const CAST_MS: i64 = 10_000;
/// Casts held, by skill.
const MAX_CASTS: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// Counts up, a line's for as long as it's there.
    pub id: u64,
    pub skill: i32,
    pub damage: i64,
    pub hits: u32,
    /// One of its hits was critical.
    pub crit: bool,
    pub basic: bool,
    pub proc: bool,
    /// Its last hit (unix ms).
    pub at: i64,
}

struct Cast {
    /// When it was cast; with its hits, the last of them.
    at: i64,
    /// On yourself: a buff, or a proc's echo.
    on_self: bool,
    /// The line its hits are on, once the first landed.
    line: Option<u64>,
}

#[derive(Default)]
pub struct HitFeed {
    /// Oldest first.
    lines: VecDeque<Line>,
    /// Your latest cast of each skill.
    casts: HashMap<i32, Cast>,
    last_id: u64,
    /// Bumped with every hit.
    rev: u64,
}

/// A hit of yours (or your summon's) on someone else.
#[derive(Debug, Clone, Copy)]
pub struct Hit {
    pub at: i64,
    pub skill: i32,
    pub damage: i64,
    pub hits: u32,
    pub crit: bool,
    pub dot: bool,
}

/// A class skill's number in its class (11_42_0350 → 42).
fn class_number(skill: i32) -> Option<i32> {
    (11_000_000..20_000_000).contains(&skill).then_some(skill / 10_000 % 100)
}

/// The weapon's plain attack.
fn is_basic(skill: i32) -> bool {
    class_number(skill) == Some(0)
}

/// A passive's, or a spirit's plain attack (1699): nothing you pressed.
fn is_passive(skill: i32) -> bool {
    matches!(class_number(skill), Some(70..=80 | 99))
}

fn is_theostone(skill: i32) -> bool {
    (30_000_000..=30_999_999).contains(&skill) || (3_000_000..=3_099_999).contains(&skill)
}

fn same_base(a: i32, b: i32) -> bool {
    a == b || (a > 0 && b > 0 && class_number(a).is_some() && base_skill(a as u32) == base_skill(b as u32))
}

impl HitFeed {
    pub fn note_cast(&mut self, at: i64, skill: i32, on_self: bool) {
        if self.casts.len() >= MAX_CASTS && !self.casts.contains_key(&skill) {
            self.casts.retain(|_, c| at - c.at <= CAST_MS);
        }
        self.casts.insert(skill, Cast { at, on_self, line: None });
    }

    pub fn note_hit(&mut self, hit: Hit) {
        let Some(id) = self.line_for(&hit) else { return };
        let Some(line) = self.lines.iter_mut().find(|l| l.id == id) else { return };
        line.damage += hit.damage;
        line.hits += hit.hits;
        line.crit |= hit.crit;
        line.at = hit.at;
        self.rev += 1;
    }

    /// The line the hit is on (which may have left the list), a new one if
    /// need be; None: a tick of a skill used long ago.
    fn line_for(&mut self, hit: &Hit) -> Option<u64> {
        let Hit { at, skill, .. } = *hit;
        if is_basic(skill) {
            // All in a row are one line: until another skill of yours comes.
            let last = self.lines.iter().rev().find(|l| !l.proc);
            if let Some(line) = last.filter(|l| l.basic && at - l.at <= BASIC_MERGE_MS) {
                return Some(line.id);
            }
            return (!hit.dot).then(|| self.open(skill, false));
        }
        if is_theostone(skill) || is_passive(skill) {
            return Some(self.joined(at, skill).unwrap_or_else(|| self.open(skill, true)));
        }
        // A part of another: its last digit isn't 0 (Ruinous Blow 11100450,
        // then its 11100068, cast on the target too), so it goes to the whole skill's use.
        let part = class_number(skill).is_some() && skill % 10 != 0;
        let own = self.casts.get(&skill).filter(|c| at - c.at <= CAST_MS && !(part && c.on_self)).map(|_| skill);
        let whole = part
            .then(|| self.casts.iter().filter(|(s, c)| *s % 10 == 0 && same_base(**s, skill) && at - c.at <= MERGE_MS).max_by_key(|(_, c)| c.at))
            .flatten()
            .map(|(&s, _)| s);
        let of = whole.or(own).or_else(|| {
            // No cast of its own: the latest of the same skill that isn't an echo.
            let casts = self.casts.iter().filter(|(s, c)| same_base(**s, skill) && at - c.at <= CAST_MS && !(*s % 10 != 0 && c.on_self));
            casts.max_by_key(|(_, c)| c.at).map(|(&s, _)| s)
        });
        if let Some(of) = of {
            let known = self.casts.get(&of).and_then(|c| c.line);
            let id = known.unwrap_or_else(|| self.open(skill, false));
            if let Some(cast) = self.casts.get_mut(&of) {
                (cast.at, cast.line) = (at.max(cast.at), Some(id));
            }
            // Off the list by now: it has had its turn (`note_hit` finds no line).
            return Some(id);
        }
        if let Some(id) = self.joined(at, skill) {
            return Some(id);
        }
        if hit.dot {
            return None;
        }
        let echo = part && self.casts.get(&skill).is_some_and(|c| c.on_self);
        Some(self.open(skill, echo))
    }

    /// The newest line of the same skill, hit a moment ago.
    fn joined(&self, at: i64, skill: i32) -> Option<u64> {
        self.lines.iter().rev().find(|l| same_base(l.skill, skill)).filter(|l| at - l.at <= MERGE_MS).map(|l| l.id)
    }

    fn open(&mut self, skill: i32, proc: bool) -> u64 {
        self.last_id += 1;
        // Procs have places of their own: they don't push your skills out.
        if self.lines.iter().filter(|l| l.proc == proc).count() >= LINES {
            if let Some(oldest) = self.lines.iter().position(|l| l.proc == proc) {
                self.lines.remove(oldest);
            }
        }
        self.lines.push_back(Line { id: self.last_id, skill, damage: 0, hits: 0, crit: false, basic: is_basic(skill), proc, at: 0 });
        self.last_id
    }

    /// The lines, newest first, if anything changed since `rev`.
    pub fn lines_since(&self, rev: u64) -> Option<(u64, Vec<Line>)> {
        (self.rev != rev).then(|| (self.rev, self.lines.iter().rev().cloned().collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RENDING: i32 = 11_010_350;
    const SLAM: i32 = 11_173_450;

    fn hit(at: i64, skill: i32, damage: i64) -> Hit {
        Hit { at, skill, damage, hits: 1, crit: false, dot: false }
    }

    fn shown(f: &HitFeed) -> Vec<(i32, i64, bool)> {
        f.lines.iter().rev().map(|l| (l.skill, l.damage, l.proc)).collect()
    }

    #[test]
    fn a_late_hit_goes_to_its_own_skill() {
        let mut f = HitFeed::default();
        f.note_cast(0, RENDING, false);
        f.note_hit(hit(50, RENDING, 100));
        f.note_cast(150, SLAM, false);
        f.note_hit(hit(200, SLAM, 500));
        f.note_hit(hit(220, RENDING, 70));
        assert_eq!(shown(&f), [(SLAM, 500, false), (RENDING, 170, false)]);
    }

    #[test]
    fn each_use_is_a_line() {
        let mut f = HitFeed::default();
        for at in [0, 400] {
            f.note_cast(at, RENDING, false);
            f.note_hit(hit(at + 50, RENDING, 100));
            f.note_hit(hit(at + 200, RENDING, 100));
        }
        assert_eq!(shown(&f), [(RENDING, 200, false), (RENDING, 200, false)]);
    }

    #[test]
    fn parts_join_their_skill_and_echoes_are_procs() {
        let mut f = HitFeed::default();
        f.note_cast(0, 11_100_450, false);
        f.note_hit(hit(50, 11_100_450, 100));
        f.note_cast(300, 11_100_068, false);
        f.note_hit(hit(300, 11_100_068, 40));
        f.note_cast(400, 11_410_008, true);
        f.note_hit(hit(450, 11_410_008, 7));
        f.note_hit(hit(460, 30_000_201, 1));
        f.note_hit(hit(470, 11_800_008, 2));
        assert_eq!(shown(&f), [(11_800_008, 2, true), (30_000_201, 1, true), (11_410_008, 7, true), (11_100_450, 140, false)]);
    }

    #[test]
    fn ticks_stay_with_their_cast_and_open_no_second_line() {
        let mut f = HitFeed::default();
        let tick = |at, skill| Hit { dot: true, ..hit(at, skill, 10) };
        // Never cast: a tick alone is no line.
        f.note_hit(tick(0, 15_050_040));
        assert!(shown(&f).is_empty());
        f.note_cast(100, 15_050_040, false);
        f.note_hit(tick(1_100, 15_050_040));
        f.note_hit(tick(2_100, 15_050_041));
        assert_eq!(shown(&f), [(15_050_040, 20, false)]);
        // Pushed off the list: gone for good.
        for i in 0..LINES as i64 {
            f.note_cast(2_200 + i, RENDING, false);
            f.note_hit(hit(2_200 + i, RENDING, 1));
        }
        f.note_hit(tick(3_100, 15_050_040));
        assert!(shown(&f).iter().all(|l| l.0 == RENDING));
    }

    #[test]
    fn basic_attacks_in_a_row_are_one_line() {
        let mut f = HitFeed::default();
        for i in 0..4 {
            f.note_cast(i * 900, 13_000_010, false);
            f.note_hit(hit(i * 900 + 50, 13_000_010, 10));
        }
        f.note_cast(3_000, 13_010_140, false);
        f.note_hit(hit(3_050, 13_010_140, 99));
        f.note_hit(hit(3_600, 13_000_010, 10));
        assert_eq!(shown(&f), [(13_000_010, 10, false), (13_010_140, 99, false), (13_000_010, 40, false)]);
    }

    #[test]
    fn a_summons_hits_group_by_their_pauses() {
        let mut f = HitFeed::default();
        f.note_hit(hit(0, 16_100_030, 5));
        f.note_hit(hit(1_000, 16_100_030, 5));
        f.note_hit(hit(9_000, 16_100_030, 5));
        assert_eq!(shown(&f), [(16_100_030, 5, false), (16_100_030, 10, false)]);
    }

    #[test]
    fn says_only_what_changed() {
        let mut f = HitFeed::default();
        assert!(f.lines_since(0).is_none());
        f.note_hit(hit(0, RENDING, 5));
        let (rev, lines) = f.lines_since(0).unwrap();
        assert_eq!(lines.len(), 1);
        assert!(f.lines_since(rev).is_none());
    }
}
