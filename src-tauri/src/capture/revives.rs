//! How often each party member has been revived in a fight that limits it.
//! Read 2026-12-18 from two captures of Cradle of Nihility [Hard] (instance
//! 600123, 2026-12-16), five players and five pulls of its last boss:
//!
//! ```text
//! 0A 61 <n varint> n × (<dbid u64> <revives u8>) <reason u8>
//! 01 0100000000000909 02 00     this member is up for the second time
//! 00 01                         a wipe or the kill: the count starts over
//! ```
//!
//! Each came in the same tick as the member's `26 8D` (they get up), you
//! included, one member at a time. The bosses before the last, which limit
//! nothing, sent none. No member got past 3 — the limit the patch notes give
//! for hard dungeons; the record itself names no limit.

use std::collections::HashMap;

use super::stream_processor::read_varint;

const KIND: [u8; 2] = [0x0A, 0x61];
const ENTRY: usize = 9;
/// More than any raid has: not this record.
const MAX_MEMBERS: usize = 40;

/// A whole frame (its length varint, type, body): the members it names, by
/// dbid, with their revives so far. Empty: the count starts over.
pub fn read(frame: &[u8]) -> Option<Vec<(u64, u8)>> {
    let at = usize::try_from(read_varint(frame, 0).length).ok().filter(|&n| n > 0)?;
    if frame.get(at..at + 2)? != KIND {
        return None;
    }
    let body = &frame[at + 2..];
    let count = read_varint(body, 0);
    let head = usize::try_from(count.length).ok().filter(|&n| n > 0)?;
    let n = usize::try_from(count.value).ok().filter(|&n| n <= MAX_MEMBERS)?;
    if body.len() != head + n * ENTRY + 1 {
        return None;
    }
    Some(
        body[head..head + n * ENTRY]
            .chunks_exact(ENTRY)
            .map(|e| (u64::from_le_bytes(e[..8].try_into().unwrap()), e[8]))
            .collect(),
    )
}

/// The counts of the fight under way.
#[derive(Debug, Default)]
pub struct Revives {
    /// The map they were told on: another one's say nothing here.
    map: Option<i32>,
    used: HashMap<u64, u8>,
}

impl Revives {
    pub fn note(&mut self, told: Vec<(u64, u8)>, map: Option<i32>) {
        if told.is_empty() || self.map != map {
            self.used.clear();
        }
        self.map = map;
        self.used.extend(told);
    }

    /// A member's revives in this fight: 0 for one not named yet, None while
    /// nobody was revived (the game doesn't say then whether it counts).
    pub fn used(&self, dbid: u64, map: Option<i32>) -> Option<u8> {
        (!self.used.is_empty() && self.map == map).then(|| self.used.get(&dbid).copied().unwrap_or(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    /// Frames of 2026-12-16, the characters' numbers swapped for made-up ones.
    const SECOND: &str = "100A6101010000000000090902 00";
    const OVER: &str = "050A610001";

    fn second() -> Vec<u8> {
        hex(&SECOND.replace(' ', ""))
    }

    #[test]
    fn a_member_revived_and_the_count_starting_over_are_read() {
        assert_eq!(read(&second()), Some(vec![(0x0909_0000_0000_0001, 2)]));
        assert_eq!(read(&hex(OVER)), Some(vec![]));
    }

    #[test]
    fn other_records_are_not_read() {
        assert_eq!(read(&hex("090961040000 00".replace(' ', "").as_str())), None, "the party's deaths");
        assert_eq!(read(&second()[..12]), None, "cut short");
        assert_eq!(read(&[]), None);
    }

    #[test]
    fn counts_last_for_the_fight_and_the_map() {
        let mut r = Revives::default();
        assert_eq!(r.used(1, Some(600123)), None, "nobody revived yet");
        r.note(vec![(1, 1)], Some(600123));
        r.note(vec![(1, 2)], Some(600123));
        assert_eq!(r.used(1, Some(600123)), Some(2));
        assert_eq!(r.used(2, Some(600123)), Some(0), "counted, not revived yet");
        assert_eq!(r.used(1, Some(1110)), None, "left the dungeon");
        r.note(vec![], Some(600123));
        assert_eq!(r.used(1, Some(600123)), None, "a wipe");
    }
}
