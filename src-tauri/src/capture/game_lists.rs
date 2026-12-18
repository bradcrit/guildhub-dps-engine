//! Your entry counts and currencies, as the game sends them.
//!
//! **Entry counts** (`0B 61` the whole list at login, `0C 61` the entries that
//! changed): Nightmare, Shugo Festival keys, Abyss time, Odyle energy … one
//! list of `<kind u8> <id u32 LE> <values>`. The kind says which values follow,
//! a zero being left out: `01` a time in ms (u64 LE), `02` a second time (u64
//! LE: Lower Reshanta's charged time, spent once the basic one is used up),
//! `03` both times, `04` the first number, `08` the second, `0c` both
//! (varints), `00` none. What the ids are, as far as
//! read from the game's own windows (2026-10-18):
//!
//! | id         | values                                        |
//! |------------|-----------------------------------------------|
//! | 1          | Shugo Festival keys (left, extras)            |
//! | 3          | Lower Reshanta time left (ms: basic, charged) |
//! | 4          | Nightmare (left, extras)                      |
//! | 60000001   | Odyle energy (basic, charged)                 |
//!
//! Season 2 moved Lower Reshanta's time: 1:00:00 basic and 6:53:19 charged on
//! 2026-12-16 (0:53:19 charged before it), then no basic and 6:37:24 charged on
//! 2026-12-18 — what's left is both together.
//!
//! The list at 00:55 on 2026-10-18 had 73 entries and ended exactly where the
//! packet did, which is what says the layout is right; the ones above changed
//! with the game's windows (Nightmare 0(+9) → 0(+8) after a run).
//!
//! **Currencies** are items in your inventory (`11 56` the whole of it at login,
//! `1B 56` the items whose amount changed): `<u32> <u32> <item id u32> <amount
//! u64> …`. The first two differ from login to login, the item id is the
//! game's, the same for every character. Only the ones in `CURRENCIES` are
//! looked for, by their id.
//!
//! **Duty missions** (`1C 8D`, Duty → Mission, at login and after each reward
//! taken): `<u32> <rewards taken today u32> <count u8> <missions …>`, a mission
//! `<slot u32> <id u32> <u32> <u32> <state u8> <n u8>` and n rewards `<item
//! u32> <amount varint> <u8> <chance u32> <u32>`. State 1 open, 3 done with the
//! reward not taken yet, 4 reward taken. The Journal's "Per Server Daily
//! Completion" counts 3 and 4: 5/5 with three rewards taken and two waiting,
//! 2026-10-26 10:44. The first number is no list: 0 → 1 on 2026-10-25, 1 → 3
//! on 2026-10-26 as the list was refreshed (the Daily Refreshes used?). The
//! list at a login after the daily reset is still yesterday's until the
//! Journal is opened: 5 done at 18:19 UTC on 2026-10-31, 0 at 18:56 as the
//! Journal opened.
//!
//! **Morph counts** (Odyle Substance Morph — the weekly limits per recipe):
//! `8F 8D` when the Morph window opens, `<u32 0> <n varint> n × (<recipe u32>
//! <count u32>)` once for the server's counts and once for your character's;
//! `8B 8D` after each morph, `00 00 01 <recipe u32> 50 05 <recipe u32> <u32 1>
//! <u32 1> <u32 0> <u32 0> <u32 0> <server count u32> <character count u32>`.
//! Read 2026-10-25 17:51–17:55: Odyle Energy (Bound) 32070002 "Per Character
//! 1/4" → 2, 32070001 "Per Server 0/16" → 1 (`87 8D`, the same before the
//! morph with `51`, is not read).
//!
//! All of these are your own character's only — the game sends nobody else's.

/// The currencies looked for: the game's item id, and the name the engine
/// gives it.
///
/// The game's top bar shows Kina and, before it, Kina plus Kina (Bound): one
/// character had 1,920 and 319,600 here, the bar 1,920 and 321,520.
pub const CURRENCIES: &[(u32, &str)] = &[
    (930_100_031, "kinah"),
    (930_100_001, "kinahBound"),
    (930_100_003, "abyssPoints"),
    (930_100_017, "nightmareCoins"),
    (930_100_011, "shugoCoins"),
];

/// One entry count: its numbers (0 when left out) and its time, if it has one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryCount {
    pub id: u32,
    pub first: u32,
    pub second: u32,
    pub ms: Option<u64>,
    /// The second time (Lower Reshanta: charged), if it has one.
    pub extra_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListUpdate {
    /// Entry counts; `whole`: the list at login, anything not in it is gone.
    Counts { entries: Vec<EntryCount>, whole: bool },
    /// Currencies as (item id, amount); `whole`: the inventory at login, a
    /// currency not in it is at 0.
    Items { items: Vec<(u32, u64)>, whole: bool },
    /// Duty missions done today (their reward taken or not).
    Duties { done: u32 },
    /// Morph counts as (recipe, count), the server's and your character's;
    /// `whole`: every recipe (the Morph window opened), one not in it is at 0.
    Morphs { server: Vec<(u32, u32)>, character: Vec<(u32, u32)>, whole: bool },
}

pub fn parse(packet: &[u8]) -> Option<ListUpdate> {
    let length = super::stream_processor::read_varint(packet, 0);
    if length.length <= 0 {
        return None;
    }
    let at = length.length as usize;
    let body = packet.get(at + 2..)?;
    match packet.get(at..at + 2)? {
        [0x0B, 0x61] => Some(ListUpdate::Counts { entries: whole_list(body)?, whole: true }),
        [0x0C, 0x61] => Some(ListUpdate::Counts { entries: changed(body)?, whole: false }),
        [0x11, 0x56] => Some(ListUpdate::Items { items: currencies_in(body), whole: true }),
        [0x1B, 0x56] => {
            let items = currencies_in(body);
            (!items.is_empty()).then_some(ListUpdate::Items { items, whole: false })
        }
        [0x1C, 0x8D] => {
            let taken = u32::from_le_bytes(body.get(4..8)?.try_into().ok()?);
            // The missions cut off (a test's): the rewards taken, at least.
            let done = missions_done(body).unwrap_or(taken);
            // Generous: only to turn away bytes that merely look like the list.
            (done <= 100).then_some(ListUpdate::Duties { done })
        }
        [0x8F, 0x8D] => morph_lists(body),
        [0x8B, 0x8D] => {
            let u32_at = |o: usize| body.get(o..o + 4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes);
            let recipe = u32_at(3)?;
            if body.get(0..3)? != [0, 0, 1] || body.get(7..9)? != [0x50, 0x05] || u32_at(9)? != recipe {
                return None;
            }
            let (server, character) = (u32_at(33)?, u32_at(37)?);
            Some(ListUpdate::Morphs { server: vec![(recipe, server)], character: vec![(recipe, character)], whole: false })
        }
        _ => None,
    }
}

/// `8F 8D`: both lists or nothing — they have to end exactly where the
/// packet does (the short `8F 8D 00 00 01 00 00 00` after a morph doesn't).
fn morph_lists(body: &[u8]) -> Option<ListUpdate> {
    if body.get(0..4)? != [0, 0, 0, 0] {
        return None;
    }
    let mut at = 4;
    let mut read = || -> Option<Vec<(u32, u32)>> {
        let n = varint(body, &mut at)? as usize;
        let pairs = body.get(at..at + n.checked_mul(8)?)?;
        at += n * 8;
        Some(pairs.chunks_exact(8).map(|p| (u32::from_le_bytes(p[0..4].try_into().unwrap()), u32::from_le_bytes(p[4..8].try_into().unwrap()))).collect())
    };
    let server = read()?;
    let character = read()?;
    (at == body.len() && !(server.is_empty() && character.is_empty()))
        .then_some(ListUpdate::Morphs { server, character, whole: true })
}

/// `1C 8D`: the missions done (state 3 or 4) — all of them read, or nothing.
fn missions_done(body: &[u8]) -> Option<u32> {
    let count = *body.get(8)?;
    let mut at = 9;
    let mut done = 0;
    for _ in 0..count {
        let state = *body.get(at + 16)?;
        let rewards = *body.get(at + 17)?;
        at += 18;
        for _ in 0..rewards {
            at += 4;
            varint(body, &mut at)?;
            at += 9;
        }
        body.get(..at)?;
        if matches!(state, 3 | 4) {
            done += 1;
        }
    }
    Some(done)
}

fn varint(body: &[u8], at: &mut usize) -> Option<u32> {
    let v = super::stream_processor::read_varint(body, *at);
    if v.length <= 0 || v.value < 0 {
        return None;
    }
    *at += v.length as usize;
    Some(v.value as u32)
}

/// The entry at `at`, and where the next begins.
fn entry_at(body: &[u8], at: usize) -> Option<(EntryCount, usize)> {
    let kind = *body.get(at)?;
    // A time together with numbers was never seen: in which order they'd
    // come is unknown, so such an entry (and the list) is not read.
    if !matches!(kind, 0x00 | 0x01 | 0x02 | 0x03 | 0x04 | 0x08 | 0x0C) {
        return None;
    }
    let id = u32::from_le_bytes(body.get(at + 1..at + 5)?.try_into().ok()?);
    let mut o = at + 5;
    let mut entry = EntryCount { id, first: 0, second: 0, ms: None, extra_ms: None };
    if kind & 0x01 != 0 {
        entry.ms = Some(u64::from_le_bytes(body.get(o..o + 8)?.try_into().ok()?));
        o += 8;
    }
    if kind & 0x02 != 0 {
        // It says the entry is a time: the first (`ms`) left out is 0.
        entry.extra_ms = Some(u64::from_le_bytes(body.get(o..o + 8)?.try_into().ok()?));
        o += 8;
        entry.ms.get_or_insert(0);
    }
    if kind & 0x04 != 0 {
        entry.first = varint(body, &mut o)?;
    }
    if kind & 0x08 != 0 {
        entry.second = varint(body, &mut o)?;
    }
    Some((entry, o))
}

/// `0b 61 <count varint> <entries>`: all of it or nothing — a list read only
/// in part would drop the rest's counts.
fn whole_list(body: &[u8]) -> Option<Vec<EntryCount>> {
    let mut at = 0;
    let count = varint(body, &mut at)? as usize;
    if count == 0 || count > 1000 {
        return None;
    }
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let (entry, next) = entry_at(body, at)?;
        entries.push(entry);
        at = next;
    }
    Some(entries)
}

/// `0c 61 <n> <entries> …`: `n` is not always the count — `00` comes with one
/// entry too (see `StreamProcessor::parse_odyle_energy_packet`) — and a byte
/// or so follows the entries. Read: at least one, as many as `n` says.
fn changed(body: &[u8]) -> Option<Vec<EntryCount>> {
    let n = (*body.first()?).max(1);
    let mut at = 1;
    let mut entries = Vec::new();
    for _ in 0..n {
        let Some((entry, next)) = entry_at(body, at) else { break };
        entries.push(entry);
        at = next;
    }
    (!entries.is_empty()).then_some(entries)
}

/// Each of `CURRENCIES` found in an inventory record: its id, then the amount.
fn currencies_in(body: &[u8]) -> Vec<(u32, u64)> {
    CURRENCIES
        .iter()
        .filter_map(|&(id, _)| {
            let needle = id.to_le_bytes();
            let at = body.windows(4).position(|w| w == needle)?;
            let amount = u64::from_le_bytes(body.get(at + 4..at + 12)?.try_into().ok()?);
            // Generous: only to turn away bytes that merely look like the record.
            (amount < 1_000_000_000_000).then_some((id, amount))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(hex: &str) -> Vec<u8> {
        hex.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    fn packet(opcode: &str, body: &str) -> Vec<u8> {
        let mut inner = bytes(opcode);
        inner.extend(bytes(body));
        // A one-byte length is enough for these; the parser only skips it.
        let mut p = vec![0x05];
        p.extend(inner);
        p
    }

    /// The start of the login list of 2026-10-18 00:55, cut to four entries.
    #[test]
    fn a_login_list_is_read_whole() {
        let p = packet("0B 61", "04 04 01 00 00 00 13 01 03 00 00 00 F0 23 2C 01 00 00 00 00 08 04 00 00 00 09 0C 01 87 93 03 0F 91 0B");
        let Some(ListUpdate::Counts { entries, whole: true }) = parse(&p) else { panic!("{:?}", parse(&p)) };
        assert_eq!(entries[0], EntryCount { id: 1, first: 19, second: 0, ms: None, extra_ms: None });
        assert_eq!(entries[1], EntryCount { id: 3, first: 0, second: 0, ms: Some(19_670_000), extra_ms: None });
        assert_eq!(entries[2], EntryCount { id: 4, first: 0, second: 9, ms: None, extra_ms: None });
        assert_eq!(entries[3], EntryCount { id: 60_000_001, first: 15, second: 1425, ms: None, extra_ms: None });
    }

    /// Bradcrit's login list of 2026-11-16 21:30:30, cut to three entries:
    /// Lower Reshanta as `02` (its basic time used up, 0:53:19 in the second
    /// time), which once left the whole list unread.
    #[test]
    fn a_second_time_alone_reads_as_no_basic_time_left() {
        let p = packet("0B 61", "03 04 01 00 00 00 10 02 03 00 00 00 18 D0 30 00 00 00 00 00 0C 04 00 00 00 06 01");
        let Some(ListUpdate::Counts { entries, whole: true }) = parse(&p) else { panic!("{:?}", parse(&p)) };
        assert_eq!(entries[1], EntryCount { id: 3, first: 0, second: 0, ms: Some(0), extra_ms: Some(3_199_000) });
        assert_eq!(entries[2], EntryCount { id: 4, first: 6, second: 1, ms: None, extra_ms: None });
    }

    /// Lower Reshanta after Season 2: both times (2026-12-16 11:13:10), and
    /// the change in the Abyss with the basic one used up (2026-12-18 08:24:20).
    #[test]
    fn both_of_reshantas_times_are_read() {
        let p = packet("0B 61", "01 03 03 00 00 00 80 EE 36 00 00 00 00 00 18 67 7A 01 00 00 00 00");
        let Some(ListUpdate::Counts { entries, whole: true }) = parse(&p) else { panic!("{:?}", parse(&p)) };
        assert_eq!(entries, vec![EntryCount { id: 3, first: 0, second: 0, ms: Some(3_600_000), extra_ms: Some(24_799_000) }]);
        let p = packet("0C 61", "00 02 03 00 00 00 A0 D4 6B 01 00 00 00 00 03");
        let Some(ListUpdate::Counts { entries, whole: false }) = parse(&p) else { panic!("{:?}", parse(&p)) };
        assert_eq!(entries, vec![EntryCount { id: 3, first: 0, second: 0, ms: Some(0), extra_ms: Some(23_844_000) }]);
    }

    #[test]
    fn a_list_that_runs_out_is_not_read() {
        assert_eq!(parse(&packet("0B 61", "05 04 01 00 00 00 13 08 04 00 00 00 09")), None);
    }

    /// After a Nightmare run, 2026-10-18 00:58:08.
    #[test]
    fn a_change_with_00_in_front_carries_its_entry() {
        let Some(ListUpdate::Counts { entries, whole: false }) = parse(&packet("0C 61", "00 08 04 00 00 00 08 03")) else { panic!() };
        assert_eq!(entries, vec![EntryCount { id: 4, first: 0, second: 8, ms: None, extra_ms: None }]);
    }

    /// Abyss points 82,325 → 72,325 for a Stigma shard, 2026-10-18 00:56:30.
    #[test]
    fn a_currency_is_found_by_its_item_id() {
        let p = packet("1B 56", "02 01 00 BA 8E 13 00 00 8A 01 00 23 33 70 37 85 1A 01 00 00 00 00 00 01 02 00 00 00 00 00 00 00 00 00 00 00 00 00 00 0F 00 00 00 B2 D6 16 00 00 09 01 00 6A 26 B4 1F 01 00 00 00 00 00 00 00");
        assert_eq!(parse(&p), Some(ListUpdate::Items { items: vec![(930_100_003, 72_325)], whole: false }));
    }

    /// After the second Duty reward of the day, 2026-10-25 13:32:32 (cut after the first mission).
    #[test]
    fn the_duty_list_says_how_many_are_done() {
        let p = packet("1C 8D", "01 00 00 00 02 00 00 00 11 0B 01 00 00 3A 20 23 00 29 01 00 00");
        assert_eq!(parse(&p), Some(ListUpdate::Duties { done: 2 }));
    }

    /// The Morph window opened, 2026-10-25 17:51:26 (cut to two recipes a list).
    #[test]
    fn the_morph_window_has_both_lists() {
        let p = packet("8F 8D", "00 00 00 00 02 71 59 E9 01 00 00 00 00 73 59 E9 01 07 00 00 00 02 72 59 E9 01 01 00 00 00 F1 97 E9 01 00 00 00 00");
        assert_eq!(
            parse(&p),
            Some(ListUpdate::Morphs { server: vec![(32_070_001, 0), (32_070_003, 7)], character: vec![(32_070_002, 1), (32_086_001, 0)], whole: true })
        );
    }

    #[test]
    fn the_short_morph_reply_is_nothing() {
        assert_eq!(parse(&packet("8F 8D", "00 00 01 00 00 00")), None);
    }

    /// The per-character Odyle recipe morphed, 2026-10-25 17:54:58: 1/4 → 2/4.
    #[test]
    fn a_morph_says_both_counts() {
        let p = packet("8B 8D", "00 00 01 72 59 E9 01 50 05 72 59 E9 01 01 00 00 00 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 02 00 00 00");
        assert_eq!(parse(&p), Some(ListUpdate::Morphs { server: vec![(32_070_002, 0)], character: vec![(32_070_002, 2)], whole: false }));
    }

    /// The list before any refresh (first number 0), 2026-10-25 13:23:49.
    #[test]
    fn the_first_number_is_no_list() {
        let p = packet("1C 8D", "00 00 00 00 00 00 00 00 0F 00 01 00 00 C7 20 23 00");
        assert_eq!(parse(&p), Some(ListUpdate::Duties { done: 0 }));
    }

    /// One reward taken, one waiting, one open — as 2026-10-26 10:44:51, cut to
    /// three missions of one reward each: the waiting one counts, as in the Journal.
    #[test]
    fn a_done_mission_counts_before_its_reward_is_taken() {
        let p = packet(
            "1C 8D",
            "03 00 00 00 01 00 00 00 03 \
             24 01 00 00 A1 20 23 00 29 01 00 00 00 00 00 00 04 01 68 26 B4 1F C8 01 00 00 E1 F5 05 00 00 00 00 \
             4E 01 00 00 B7 20 23 00 2C 01 00 00 00 00 00 00 03 01 37 33 70 37 F4 03 00 00 E1 F5 05 00 00 00 00 \
             4B 01 00 00 D3 20 23 00 00 00 00 00 00 00 00 00 01 01 21 33 70 37 A0 99 02 00 40 8A F7 01 00 00 00 00",
        );
        assert_eq!(parse(&p), Some(ListUpdate::Duties { done: 2 }));
    }

    #[test]
    fn an_item_change_without_a_currency_is_nothing() {
        let p = packet("1B 56", "01 01 00 A6 9B 12 00 00 5B 01 00 21 F4 CB 1F 34 50 00 00 00 00 00 00 01 26");
        assert_eq!(parse(&p), None);
    }
}
