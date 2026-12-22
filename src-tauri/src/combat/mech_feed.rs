//! What the bosses around you are up to, live, for the Companion's mechanic
//! overlay (the engine's `mech` event): each NPC skill cast with who cast it,
//! where and which way, the helper NPCs as they come, move and go, the
//! bosses' HP, and what monsters put on the party (a boss's marks).
//!
//! The same readings a saved fight's track is made of (`combat::fight_track`),
//! but as they come and as changes only. Only inside a dungeon. Which skill is
//! which mechanic is the Companion's to know.

use std::collections::HashMap;

use serde_json::{json, Value};

use super::data_storage::DataStorage;
use crate::capture::positions::Position;

/// A mob is told again once it moved this far (cm) or turned this much.
const MOVED_CM: f32 = 50.0;
const TURNED_DEG: f32 = 4.0;
/// Everything is told again this often: a reader that came late or fell behind is right again.
const FULL_EVERY_MS: i64 = 5_000;
/// What's on the players is looked at this often.
const MARKS_EVERY_MS: i64 = 100;
/// More players than any raid: a crowd, not a party.
const MAX_PLAYERS: usize = 40;

#[derive(Default)]
pub struct MechFeed {
    /// Inside a dungeon at the last look.
    live: bool,
    cast_seq: u64,
    mobs: HashMap<i32, (i32, Position, Option<f32>)>,
    bosses: Vec<Value>,
    marks: Vec<(u32, i32, i64, Option<i64>)>,
    marks_at: i64,
    full_at: i64,
}

/// Metres, to the decimetre.
fn m(v: f32) -> f64 {
    (f64::from(v) / 10.0).round() / 10.0
}

fn turned(a: Option<f32>, b: Option<f32>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => ((a - b + 540.0).rem_euclid(360.0) - 180.0).abs() > TURNED_DEG,
        (a, b) => a.is_some() != b.is_some(),
    }
}

impl MechFeed {
    /// What changed since the last call, as the `mech` event — none: nothing.
    pub fn tick(&mut self, storage: &DataStorage, now: i64) -> Option<String> {
        if storage.current_dungeon_id() <= 0 {
            let was = std::mem::take(self).live;
            // The casts of outside aren't told on the way in.
            self.cast_seq = storage.mech_casts_after(u64::MAX).0;
            return was.then(|| json!({ "at": now, "left": true }).to_string());
        }
        let first = !self.live;
        self.live = true;
        let full = first || now - self.full_at >= FULL_EVERY_MS;
        let mut out = serde_json::Map::new();

        let mobs = storage.mech_mobs();
        let mut told = Vec::new();
        let mut bosses = Vec::new();
        for &(id, code, pos, hdg) in &mobs {
            if storage.is_boss(id) {
                let max = storage.get_mob_hp(id).filter(|&h| h > 0);
                let hp = max.zip(storage.get_mob_current_hp(id)).map(|(max, hp)| (hp.clamp(0, max) * 1000 + max / 2) / max);
                bosses.push(json!({ "id": id, "npc": code, "hp": hp, "fought": storage.is_damage_target(id) }));
            }
            let changed = self.mobs.get(&id).is_none_or(|(c, p, h)| *c != code || (p.x - pos.x).hypot(p.y - pos.y) > MOVED_CM || turned(*h, hdg));
            if full || changed {
                told.push(json!([id, code, m(pos.x), m(pos.y), hdg.map(f32::round)]));
                self.mobs.insert(id, (code, pos, hdg));
            }
        }
        let here: std::collections::HashSet<i32> = mobs.iter().map(|mob| mob.0).collect();
        let gone: Vec<i32> = self.mobs.keys().filter(|id| !here.contains(id)).copied().collect();
        for id in &gone {
            self.mobs.remove(id);
        }
        if !told.is_empty() {
            out.insert("npcs".into(), told.into());
        }
        if !gone.is_empty() {
            out.insert("gone".into(), gone.into());
        }
        if full || bosses != self.bosses {
            out.insert("bosses".into(), bosses.clone().into());
            self.bosses = bosses;
        }

        let (seq, casts) = storage.mech_casts_after(self.cast_seq);
        self.cast_seq = seq;
        let me = storage.local_player_id();
        let casts: Vec<Value> = casts
            .into_iter()
            // A player not known as one yet (came before the meter): their skills have eight digits.
            .filter(|(c, code, ..)| !first && !(*code == 0 && c.skill >= 10_000_000))
            .map(|(c, code, from, hdg)| {
                json!({
                    "at": c.at, "by": c.caster, "npc": code, "skill": c.skill,
                    "x": m(c.pos.x), "y": m(c.pos.y), "aimed": c.aimed, "onYou": c.target > 0 && Some(i64::from(c.target)) == me,
                    "from": from.map(|p| [m(p.x), m(p.y)]), "hdg": hdg.map(f32::round),
                })
            })
            .collect();
        if !casts.is_empty() {
            out.insert("casts".into(), casts.into());
        }

        if full || now - self.marks_at >= MARKS_EVERY_MS {
            self.marks_at = now;
            let mut marks: Vec<(u32, i32, i64, Option<i64>)> = Vec::new();
            for player in storage.mech_players().into_iter().take(MAX_PLAYERS) {
                for (i, end) in storage.abnormals_on(player) {
                    if storage.is_hostile_caster(i.caster) && end.is_none_or(|e| e > now) {
                        marks.push((i.abnormal, player, i.timer_start_ms, end));
                    }
                }
            }
            // What a boss puts on itself tells some mechanics before they come (Solemn
            // Valkan's red or blue barrier 3.3 s before his charge). The players' own
            // debuffs on him are left out: they'd change all the time.
            for &(id, ..) in mobs.iter().filter(|mob| storage.is_boss(mob.0)) {
                for (i, end) in storage.abnormals_on(id) {
                    if (i.caster == id || storage.is_hostile_caster(i.caster)) && end.is_none_or(|e| e > now) {
                        marks.push((i.abnormal, id, i.timer_start_ms, end));
                    }
                }
            }
            marks.sort_unstable();
            if full || marks != self.marks {
                let list: Vec<Value> = marks.iter().map(|&(id, on, at, end)| json!({ "id": id, "on": on, "you": Some(i64::from(on)) == me, "at": at, "end": end })).collect();
                out.insert("marks".into(), list.into());
                self.marks = marks;
            }
        }

        if full {
            self.full_at = now;
            out.insert("full".into(), true.into());
        }
        if out.is_empty() {
            return None;
        }
        out.insert("at".into(), now.into());
        Some(Value::Object(out).to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_told_outside_a_dungeon() {
        let storage = DataStorage::new();
        let mut feed = MechFeed::default();
        assert_eq!(feed.tick(&storage, 1_000), None);
        assert_eq!(feed.tick(&storage, 1_050), None);
    }

    #[test]
    fn a_turn_counts_the_short_way_round() {
        assert!(!turned(Some(359.0), Some(1.0)));
        assert!(turned(Some(350.0), Some(10.0)));
        assert!(turned(None, Some(10.0)));
    }
}
