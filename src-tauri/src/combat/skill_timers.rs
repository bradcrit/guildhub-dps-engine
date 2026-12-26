//! What the skill records (`capture::skill_casts`) add up to: your skills'
//! cooldowns, what each monster is casting and when it lands, and the time
//! limit of a boss that has one — for GuildHub Companion's cooldown bar and
//! cast bar.
//!
//! A monster's cast time isn't in its record, so it is learned: the time from
//! a monster's `02 38` to its first hit with that skill (`note_hit`), kept per
//! skill as the median of the last few — the same skill took the same time to
//! within ±60 ms in our captures. The learned times outlive the session
//! (`learned`, `set_learned`), so a boss's second pull already has them.

use std::collections::{HashMap, VecDeque};

use crate::capture::skill_casts::{base_skill, is_npc_skill, Record};

/// A hit later than this after a cast isn't that cast's.
const MAX_CAST_MS: i64 = 6_000;
/// Samples kept per skill.
const SAMPLES: usize = 5;
/// A cast with no learned time is shown this long at most.
const UNKNOWN_CAST_SHOWN_MS: i64 = 3_000;
/// A skill thought full this long that then has fewer charges left than one
/// use takes has a lower maximum now (another speciality).
const SURELY_FULL_MS: i64 = 2_000;
/// A load ending this much later than it was to is a new one.
const NEW_LOAD_MS: i64 = 300;
/// Most skills whose cast times are kept.
const MAX_LEARNED: usize = 5_000;
/// Casts held per monster, oldest dropped: an open-world fight has dozens.
const MAX_CASTERS: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cooldown {
    /// The skill without its specialization digits (`base_skill`).
    pub skill: u32,
    /// With charges: when the next one is back.
    pub ends_ms: i64,
    pub total_ms: u32,
    /// (left, most) of a skill with charges.
    pub charges: Option<(u8, u8)>,
}

/// A skill with charges. The game says how many are left as it's used and as
/// anything moves them (`22 38`); in between they are counted up here.
#[derive(Debug, Clone)]
struct Charges {
    left: u8,
    max: u8,
    /// When the load running began; full: when it became so.
    since_ms: i64,
    /// When the next charge is back.
    next_ms: i64,
    /// How long a load takes, by the charges there were as it ran: Ruinous
    /// Blow's first takes 40 s, its second 20 s.
    loads: HashMap<u8, i64>,
}

impl Charges {
    fn full(&self) -> bool {
        self.left >= self.max
    }

    /// Counts up the charges back by `now_ms`.
    fn advance(&mut self, now_ms: i64) {
        while !self.full() && self.next_ms <= now_ms {
            self.load_done(self.next_ms);
        }
    }

    /// The load running is done at `at_ms`, the next one begins.
    fn load_done(&mut self, at_ms: i64) {
        let last = (self.next_ms - self.since_ms).max(1);
        self.left += 1;
        self.since_ms = at_ms;
        if !self.full() {
            self.next_ms = at_ms + self.loads.get(&self.left).copied().unwrap_or(last).max(1);
        }
    }

    /// Used at `now_ms`: `left` charges after it, the next one in `ms`.
    fn used(&mut self, left: u8, ms: i64, now_ms: i64) {
        self.advance(now_ms);
        let was_full = self.full();
        let max = left.saturating_add(1);
        if max > self.max || (was_full && max < self.max && now_ms - self.since_ms > SURELY_FULL_MS) {
            self.max = max.max(2);
        }
        // From full the load begins now, else it was running already.
        if was_full || max >= self.max {
            self.since_ms = now_ms;
        }
        self.left = left;
        self.next_ms = now_ms + ms;
        self.loads.insert(left, self.next_ms - self.since_ms);
    }
}

impl Charges {
    fn full_of(max: u8, now_ms: i64) -> Self {
        Charges { left: max, max, since_ms: now_ms, next_ms: now_ms, loads: HashMap::new() }
    }

    /// The game says `left` are there at `now_ms` and the next is back in
    /// `ms` (None: nothing loading).
    fn told(&mut self, left: u8, ms: Option<i64>, now_ms: i64) {
        self.advance(now_ms);
        let (was_full, before) = (self.full(), self.left);
        self.left = left;
        let Some(ms) = ms else {
            self.max = self.max.max(left);
            if !(was_full && self.full()) {
                self.since_ms = now_ms;
            }
            // The last but one without a time: the last follows at once.
            self.next_ms = now_ms;
            self.advance(now_ms);
            return;
        };
        self.max = self.max.max(left.saturating_add(1));
        let next_ms = now_ms + ms;
        if !was_full && left < before {
            // Used, its `02 38` still to come: the load runs on.
        } else if !was_full && left == before && next_ms <= self.next_ms + NEW_LOAD_MS {
            // The load running, cut: its start moves along, so the bar keeps
            // the length it had.
            self.since_ms = (self.since_ms + next_ms - self.next_ms).min(now_ms);
        } else {
            // A new load, begun before now if a cut went into it.
            self.since_ms = next_ms - self.loads.get(&left).copied().unwrap_or(ms).max(ms);
        }
        self.next_ms = next_ms;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NpcCast {
    pub skill: u32,
    pub target: i32,
    pub started_ms: i64,
    /// The learned cast time, None while not known.
    pub cast_ms: Option<u32>,
}

#[derive(Default)]
pub struct SkillTimers {
    /// Your cooldowns, by base skill.
    cooldowns: HashMap<u32, Cooldown>,
    /// Your skills with charges used so far, by base skill.
    charges: HashMap<u32, Charges>,
    /// Each monster's latest cast; `landed` once its first hit came.
    casts: HashMap<i32, (NpcCast, bool)>,
    /// Cast time samples (ms) per monster skill, newest last.
    samples: HashMap<u32, VecDeque<u32>>,
    /// Bumped whenever `samples` changes, for saving (`learned_since`).
    seq: u64,
    /// Time limits of the bosses pulled (unix ms).
    deadlines: HashMap<i32, i64>,
}

impl SkillTimers {
    /// One skill record at `now_ms`; `me` is your entity, when known.
    pub fn note(&mut self, record: Record, now_ms: i64, me: Option<i32>) {
        match record {
            Record::Cast(cast) => {
                if Some(cast.actor) == me {
                    let skill = base_skill(cast.skill);
                    if let Some((left, ms)) = cast.charges {
                        self.cooldowns.remove(&skill);
                        let max = left.saturating_add(1).max(2);
                        self.charges
                            .entry(skill)
                            .or_insert_with(|| Charges::full_of(max, now_ms))
                            .used(left, i64::from(ms), now_ms);
                    } else if cast.cooldown_ms > 0 {
                        // Its speciality with the charges is off.
                        self.charges.remove(&skill);
                        self.cooldowns.insert(skill, Cooldown { skill, ends_ms: now_ms + i64::from(cast.cooldown_ms), total_ms: cast.cooldown_ms, charges: None });
                    }
                } else if is_npc_skill(cast.skill) {
                    if self.casts.len() >= MAX_CASTERS && !self.casts.contains_key(&cast.actor) {
                        let oldest = self.casts.iter().min_by_key(|(_, (c, _))| c.started_ms).map(|(&id, _)| id);
                        if let Some(id) = oldest {
                            self.casts.remove(&id);
                        }
                    }
                    let cast_ms = self.cast_time(cast.skill);
                    self.casts.insert(cast.actor, (NpcCast { skill: cast.skill, target: cast.target, started_ms: now_ms, cast_ms }, false));
                }
            }
            Record::Cooldowns(list) => {
                for (skill, left) in list {
                    let skill = base_skill(skill);
                    if let Some(c) = self.charges.get_mut(&skill) {
                        c.advance(now_ms);
                        // The load running, moved. At 0 one charge is back;
                        // whether a reset fills them all isn't known, and
                        // one too few shown is the safer mistake.
                        if left > 0 {
                            if c.full() {
                                c.left = c.max - 1;
                                c.since_ms = now_ms;
                            }
                            c.next_ms = now_ms + i64::from(left);
                        } else if !c.full() {
                            c.load_done(now_ms);
                        }
                        continue;
                    }
                    if left == 0 {
                        self.cooldowns.remove(&skill);
                        continue;
                    }
                    // A reduction keeps the bar's length; a cooldown first
                    // heard of here (at login) is as long as what's left.
                    let total_ms = self.cooldowns.get(&skill).map_or(left, |c| c.total_ms.max(left));
                    self.cooldowns.insert(skill, Cooldown { skill, ends_ms: now_ms + i64::from(left), total_ms, charges: None });
                }
            }
            Record::Charges { skill, left, next_ms } => {
                let skill = base_skill(skill);
                self.cooldowns.remove(&skill);
                self.charges
                    .entry(skill)
                    .or_insert_with(|| Charges::full_of(left.max(2), now_ms))
                    .told(left, next_ms.map(i64::from), now_ms);
            }
            Record::Battle { entity, on, deadline_ms } => match (on, deadline_ms) {
                (true, Some(deadline)) => {
                    self.deadlines.insert(entity, deadline);
                }
                (false, _) => {
                    self.deadlines.remove(&entity);
                }
                _ => {}
            },
        }
    }

    /// A hit by `actor` with `skill` at `now_ms`: the first after its cast
    /// says how long the cast took.
    pub fn note_hit(&mut self, actor: i32, skill: u32, now_ms: i64) {
        let Some((cast, landed)) = self.casts.get_mut(&actor) else { return };
        if *landed || cast.skill != skill {
            return;
        }
        *landed = true;
        let took = now_ms - cast.started_ms;
        if !(0..=MAX_CAST_MS).contains(&took) {
            return;
        }
        if self.samples.len() >= MAX_LEARNED && !self.samples.contains_key(&skill) {
            return;
        }
        let samples = self.samples.entry(skill).or_default();
        samples.push_back(took as u32);
        if samples.len() > SAMPLES {
            samples.pop_front();
        }
        self.seq += 1;
    }

    /// The learned cast time of a monster skill: the median of its samples.
    pub fn cast_time(&self, skill: u32) -> Option<u32> {
        let samples = self.samples.get(&skill)?;
        let mut sorted: Vec<u32> = samples.iter().copied().collect();
        sorted.sort_unstable();
        sorted.get(sorted.len() / 2).copied()
    }

    /// Your cooldowns still running at `now_ms`, the soonest back first;
    /// skills with charges while one is missing.
    pub fn cooldowns(&mut self, now_ms: i64) -> Vec<Cooldown> {
        self.cooldowns.retain(|_, c| c.ends_ms > now_ms);
        let mut out: Vec<Cooldown> = self.cooldowns.values().copied().collect();
        for (&skill, c) in &mut self.charges {
            c.advance(now_ms);
            if !c.full() {
                let total_ms = u32::try_from(c.next_ms - c.since_ms).unwrap_or(0);
                out.push(Cooldown { skill, ends_ms: c.next_ms, total_ms, charges: Some((c.left, c.max)) });
            }
        }
        out.sort_by_key(|c| (c.ends_ms, c.skill));
        out
    }

    /// Your skills with every charge there at `now_ms`, as (skill, charges).
    /// Only those the game has named since the login.
    pub fn charged(&mut self, now_ms: i64) -> Vec<(u32, u8)> {
        let mut out = Vec::new();
        for (&skill, c) in &mut self.charges {
            c.advance(now_ms);
            if c.full() {
                out.push((skill, c.max));
            }
        }
        out.sort_unstable();
        out
    }

    /// What `entity` is casting at `now_ms`: its latest cast while it hasn't
    /// landed — up to its learned time (plus a little), or
    /// UNKNOWN_CAST_SHOWN_MS while the time isn't known.
    pub fn casting(&self, entity: i32, now_ms: i64) -> Option<NpcCast> {
        let &(cast, landed) = self.casts.get(&entity)?;
        let shown = cast.cast_ms.map_or(UNKNOWN_CAST_SHOWN_MS, |ms| i64::from(ms) + 250);
        (!landed && now_ms - cast.started_ms <= shown).then_some(cast)
    }

    /// The time limit of `entity`, a boss pulled that has one (unix ms).
    pub fn deadline(&self, entity: i32) -> Option<i64> {
        self.deadlines.get(&entity).copied()
    }

    /// Every learned cast time (skill → ms) when they changed since `seq`, with
    /// the new seq.
    pub fn learned_since(&self, seq: u64) -> Option<(u64, HashMap<u32, Vec<u32>>)> {
        (self.seq != seq).then(|| (self.seq, self.samples.iter().map(|(&k, v)| (k, v.iter().copied().collect())).collect()))
    }

    /// Cast times saved by an earlier session (`learned_since`).
    pub fn set_learned(&mut self, learned: HashMap<u32, Vec<u32>>) {
        self.samples = learned
            .into_iter()
            .filter(|(skill, _)| is_npc_skill(*skill))
            .take(MAX_LEARNED)
            .map(|(skill, v)| {
                let mut kept: VecDeque<u32> = v.into_iter().filter(|&ms| i64::from(ms) <= MAX_CAST_MS).collect();
                while kept.len() > SAMPLES {
                    kept.pop_front();
                }
                (skill, kept)
            })
            .filter(|(_, kept)| !kept.is_empty())
            .collect();
    }

    /// A login (character switch, reconnect): the cooldowns were the last
    /// character's. The game sends the new one's running cooldowns (`47 38`)
    /// as it enters the world.
    pub fn login(&mut self) {
        self.cooldowns.clear();
        self.charges.clear();
        self.casts.clear();
        self.deadlines.clear();
    }

    /// A map load: the monsters cast nothing anymore, their limits are gone.
    pub fn map_load(&mut self) {
        self.casts.clear();
        self.deadlines.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::skill_casts::Cast;

    fn cast(actor: i32, skill: u32, cooldown_ms: u32) -> Record {
        Record::Cast(Cast { actor, skill, target: 7, cooldown_ms, speed: 10_000, charges: None })
    }

    fn charge(skill: u32, left: u8, ms: u32) -> Record {
        Record::Cast(Cast { actor: 7, skill, target: 7, cooldown_ms: 0, speed: 10_000, charges: Some((left, ms)) })
    }

    /// (charges left, when the next is back) of the one skill loading.
    fn loading(t: &mut SkillTimers, now_ms: i64) -> Option<(u8, i64, u32)> {
        t.cooldowns(now_ms).first().map(|c| (c.charges.unwrap().0, c.ends_ms, c.total_ms))
    }

    /// Ruinous Blow as captured: 18.2 s for its second charge, twice that
    /// for its first.
    #[test]
    fn charges_count_down_and_up() {
        let mut t = SkillTimers::default();
        t.note(charge(11_100_340, 1, 18_200), 0, Some(7));
        assert_eq!(loading(&mut t, 0), Some((1, 18_200, 18_200)));
        t.note(charge(11_100_340, 0, 36_100), 300, Some(7));
        assert_eq!(loading(&mut t, 300), Some((0, 36_400, 36_400)));
        // Its other hits come as casts without charges.
        t.note(cast(7, 11_100_058, 0), 600, Some(7));
        assert_eq!(loading(&mut t, 36_399), Some((0, 36_400, 36_400)));
        assert_eq!(loading(&mut t, 36_400), Some((1, 54_600, 18_200)));
        assert!(t.charged(54_599).is_empty());
        assert_eq!(t.charged(54_600), [(11_100_000, 2)]);
        assert!(t.cooldowns(54_600).is_empty());
        // Long unused, then from full again.
        t.note(charge(11_100_340, 1, 18_200), 200_000, Some(7));
        assert_eq!(loading(&mut t, 200_000), Some((1, 218_200, 18_200)));
        t.login();
        assert!(t.cooldowns(200_000).is_empty() && t.charged(300_000).is_empty());
    }

    /// An Assassin's skill with three charges, as captured: used again after
    /// a load came back, the running one keeps its progress.
    #[test]
    fn three_charges_used_between_loads() {
        let mut t = SkillTimers::default();
        for (at, left, ms) in [(0, 2, 12_500), (7_500, 1, 5_000), (8_000, 0, 4_500)] {
            t.note(charge(13_060_150, left, ms), at, Some(7));
            assert_eq!(loading(&mut t, at), Some((left, 12_500, 12_500)));
        }
        assert_eq!(loading(&mut t, 12_500), Some((1, 25_000, 12_500)));
        t.note(charge(13_060_150, 0, 11_500), 13_500, Some(7));
        assert_eq!(loading(&mut t, 13_500), Some((0, 25_000, 12_500)));
        assert_eq!(t.charged(50_000), [(13_060_000, 3)]);
        // With a speciality less: two from full.
        t.note(charge(13_060_150, 1, 12_500), 60_000, Some(7));
        assert_eq!(t.charged(80_000), [(13_060_000, 2)]);
        // Without any: an ordinary cooldown.
        t.note(cast(7, 13_060_140, 12_500), 90_000, Some(7));
        assert!(t.charged(200_000).is_empty());
    }

    #[test]
    fn the_server_moves_a_load() {
        let mut t = SkillTimers::default();
        t.note(charge(11_110_040, 1, 18_000), 0, Some(7));
        t.note(charge(11_110_040, 0, 17_000), 1_000, Some(7));
        t.note(Record::Cooldowns(vec![(11_110_000, 5_000)]), 2_000, Some(7));
        assert_eq!(loading(&mut t, 2_000).map(|l| (l.0, l.1)), Some((0, 7_000)));
        t.note(Record::Cooldowns(vec![(11_110_000, 0)]), 3_000, Some(7));
        assert_eq!(loading(&mut t, 3_000), Some((1, 21_000, 18_000)));
    }

    fn told(skill: u32, left: u8, next_ms: Option<u32>) -> Record {
        Record::Charges { skill, left, next_ms }
    }

    /// Ruinous Blow as captured on 2026-12-25, Rending Blow's hits taking
    /// time off it.
    #[test]
    fn the_game_moves_the_charges() {
        const RUINOUS: u32 = 11_103_450;
        let mut t = SkillTimers::default();
        t.note(charge(RUINOUS, 1, 15_500), 0, Some(7));
        t.note(told(RUINOUS, 1, Some(13_650)), 848, Some(7));
        assert_eq!(loading(&mut t, 848), Some((1, 14_498, 15_500)), "shorter by a second, the bar as long");
        t.note(told(RUINOUS, 1, Some(550)), 4_950, Some(7));
        // The rest cut: a 1 without a time, then the 2.
        t.note(told(RUINOUS, 1, None), 5_350, Some(7));
        t.note(told(RUINOUS, 2, None), 5_350, Some(7));
        assert!(t.cooldowns(5_350).is_empty());
        assert_eq!(t.charged(5_350), [(11_100_000, 2)]);

        // Both used, the record a moment before the use's own.
        t.note(charge(RUINOUS, 1, 17_500), 10_000, Some(7));
        t.note(told(RUINOUS, 1, Some(11_200)), 13_300, Some(7));
        t.note(told(RUINOUS, 0, Some(28_200)), 13_800, Some(7));
        t.note(charge(RUINOUS, 0, 28_200), 13_800, Some(7));
        assert_eq!(loading(&mut t, 13_800), Some((0, 42_000, 35_000)));
        // A charge back by a cut, what was left over in the next load.
        t.note(told(RUINOUS, 0, Some(700)), 20_000, Some(7));
        t.note(told(RUINOUS, 1, Some(16_900)), 20_302, Some(7));
        let (left, ends, total) = loading(&mut t, 20_302).unwrap();
        assert_eq!((left, ends), (1, 37_202));
        assert_eq!(total, 17_500);
    }

    /// As you enter the world: every charge there, without a use so far; or
    /// one missing.
    #[test]
    fn charges_are_known_from_the_login() {
        let mut t = SkillTimers::default();
        t.note(told(11_110_030, 2, None), 0, None);
        assert_eq!(t.charged(0), [(11_110_000, 2)]);
        t.note(told(11_110_030, 0, Some(5_950)), 1_000, None);
        assert_eq!(loading(&mut t, 1_000), Some((0, 6_950, 5_950)));
        t.note(told(11_110_030, 1, Some(17_500)), 6_948, None);
        assert_eq!(loading(&mut t, 6_948), Some((1, 24_448, 17_500)));
    }

    #[test]
    fn your_casts_go_on_cooldown_and_the_server_moves_them() {
        let mut t = SkillTimers::default();
        t.note(cast(7, 18_010_140, 8_000), 1_000, Some(7));
        t.note(cast(8, 18_020_140, 8_000), 1_000, Some(7));
        assert_eq!(t.cooldowns(1_000), [Cooldown { skill: 18_010_000, ends_ms: 9_000, total_ms: 8_000, charges: None }]);
        t.note(Record::Cooldowns(vec![(18_010_140, 2_000)]), 3_000, Some(7));
        assert_eq!(t.cooldowns(3_000), [Cooldown { skill: 18_010_000, ends_ms: 5_000, total_ms: 8_000, charges: None }]);
        t.note(Record::Cooldowns(vec![(18_010_000, 0)]), 3_500, Some(7));
        assert!(t.cooldowns(3_500).is_empty());
        t.note(cast(7, 10_000, 0), 4_000, Some(7));
        assert!(t.cooldowns(9_000).is_empty());
    }

    #[test]
    fn a_monster_cast_time_is_learned_from_its_first_hit() {
        let mut t = SkillTimers::default();
        t.note(cast(500, 1_228_880, 1_000), 10_000, Some(7));
        assert_eq!(t.casting(500, 10_100).map(|c| c.cast_ms), Some(None));
        t.note_hit(500, 1_228_880, 10_606);
        t.note_hit(500, 1_228_880, 10_900);
        assert_eq!(t.casting(500, 10_700), None, "landed");
        for (at, took) in [(20_000, 642), (30_000, 611)] {
            t.note(cast(500, 1_228_880, 1_000), at, Some(7));
            t.note_hit(500, 1_228_880, at + took);
        }
        assert_eq!(t.cast_time(1_228_880), Some(611));
        t.note(cast(501, 1_228_880, 1_000), 40_000, Some(7));
        assert_eq!(t.casting(501, 40_300), Some(NpcCast { skill: 1_228_880, target: 7, started_ms: 40_000, cast_ms: Some(611) }));
        assert_eq!(t.casting(501, 41_000), None, "past its time");
        // A player's skill is no cast to show.
        t.note(cast(502, 16_110_000, 14_500), 40_000, Some(7));
        assert_eq!(t.casting(502, 40_100), None);
    }

    #[test]
    fn learned_times_survive_a_restart() {
        let mut t = SkillTimers::default();
        t.note(cast(500, 1_233_610, 0), 0, None);
        t.note_hit(500, 1_233_610, 1_154);
        let (seq, learned) = t.learned_since(0).unwrap();
        assert!(t.learned_since(seq).is_none());
        let mut next = SkillTimers::default();
        next.set_learned(learned);
        assert_eq!(next.cast_time(1_233_610), Some(1_154));
    }

    #[test]
    fn a_login_drops_the_last_characters_cooldowns() {
        let mut timers = SkillTimers::default();
        timers.note(cast(7, 14_000_010, 30_000), 1_000, Some(7));
        assert_eq!(timers.cooldowns(2_000).len(), 1);
        timers.login();
        assert!(timers.cooldowns(2_000).is_empty());
    }

    #[test]
    fn a_timed_boss_keeps_its_limit_until_out_of_combat() {
        let mut t = SkillTimers::default();
        t.note(Record::Battle { entity: 900, on: true, deadline_ms: Some(1_000_000) }, 0, None);
        t.note(Record::Battle { entity: 900, on: true, deadline_ms: None }, 1, None);
        assert_eq!(t.deadline(900), Some(1_000_000));
        t.note(Record::Battle { entity: 900, on: false, deadline_ms: None }, 2, None);
        assert_eq!(t.deadline(900), None);
    }
}
