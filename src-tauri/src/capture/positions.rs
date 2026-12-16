//! Where entities are in the world, as the game tells it — for the pet
//! tracker's distances (gh_engine `npcs`) and your own spot (`self.pos`).
//!
//! A position is three `f32` LE (x, y, z) in the game's units (cm: running
//! covers ~5 m/s). The game never sends your own movement back to you — the
//! client sends it, encrypted — so your spot comes only from records that
//! happen to carry it:
//!
//! - `21 36 <load count u32> <map u32> <u32> <u32 0> <pos>`: a map load (a
//!   zone load, a teleport), with where it puts you — ~3.5 s ahead of the
//!   `23 36` that says the same (2026-10-25; dr89mh/aion2-cube-radar P7).
//! - `23 36 00 <5 × 00> <pos>`: you were put somewhere (a zone load, a
//!   teleport). Entity 0 is you.
//! - `2A 38 <entity> 01 <flags u8> <instance varint> <effect u32> <duration
//!   u64> <time u64> <source varint> <varint> [flags 0x13: <u32>] <u8> <pos>`:
//!   an effect lands on an entity, at its spot. Every buff, debuff and hit
//!   effect on you — several a second in a fight, every few seconds while
//!   running. (Its sibling `2B 38` repeats the spot an effect was first
//!   applied at: old, not used.)
//! - `02 38 <caster> 00 <skill u32> <u8> <flags u8> <target varint> <f32>
//!   [flags & 2: <pos>]`: a skill used at a target, at the target's spot —
//!   yours when you aim it at yourself, the mob's otherwise.
//! - `1A/1B/1C/3C 37 <entity> <u8> [<u8>] <pos>`: a mob or player moves (one
//!   or two bytes before the spot, by the first one's kind — both are tried).
//! - `41 36 <entity> <u8> <u16> <u32> 00 02 <pos>`: a mob or summon spawns.
//!   Since Season 2 (2026-12-16) the `u16` is a `u32` (`20 00` became
//!   `20 00 00 00`), so the spot sits two bytes later; both are read.
//!
//! Read off two captures (2026-10-23, 22:20 and 22:32): teleport, run, three
//! kills, run on. The spots of the effects on you followed the run at ~5 m/s
//! and met the mobs' own spots (moves, spawns) within skill range at each kill.

use super::stream_processor::read_varint;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Position {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Position {
    /// The distance on the ground (x/y) in metres.
    pub fn metres_to(&self, other: &Position) -> f32 {
        ((self.x - other.x).powi(2) + (self.y - other.y).powi(2)).sqrt() / 100.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Spotted {
    /// You, put somewhere (`23 36` with entity 0).
    You(Position),
    /// An entity (you among them) at a spot.
    Entity(i32, Position),
}

/// The spot one game packet (a whole frame) tells of, if any.
pub fn parse(packet: &[u8]) -> Option<Spotted> {
    let length = read_varint(packet, 0);
    if length.length <= 0 {
        return None;
    }
    let at = length.length as usize;
    let op = packet.get(at..at + 2)?;
    if op == [0x21, 0x36] {
        return (packet.get(at + 14..at + 18)? == [0, 0, 0, 0]).then(|| position_at(packet, at + 18)).flatten().map(Spotted::You);
    }
    let entity = read_varint(packet, at + 2);
    if entity.length <= 0 {
        return None;
    }
    let after = at + 2 + entity.length as usize;
    match op {
        [0x23, 0x36] if entity.value == 0 => position_at(packet, after + 5).map(Spotted::You),
        [0x2A, 0x38] => effect(packet, after).map(|pos| Spotted::Entity(entity.value, pos)),
        [0x02, 0x38] => skill_target(packet, after),
        [0x1A | 0x1B | 0x1C | 0x3C, 0x37] => {
            position_at(packet, after + 1).or_else(|| position_at(packet, after + 2)).map(|pos| Spotted::Entity(entity.value, pos))
        }
        [0x41, 0x36] => spawn_spot(packet, after).and_then(|at| position_at(packet, at)).map(|pos| Spotted::Entity(entity.value, pos)),
        _ => None,
    }
}

/// Where the spot of a spawn (`41 36`) starts, `after` being the byte past its
/// entity: behind `<u8> <u16> <u32> <u8> 02` until Season 2, behind
/// `<u8> <u32> <u32> <u8> 02` since (2026-12-16). The one that has a spot there
/// wins, the old one first.
fn spawn_spot(packet: &[u8], after: usize) -> Option<usize> {
    [8, 10]
        .into_iter()
        .find(|&k| packet.get(after + k) == Some(&0x02) && position_at(packet, after + k + 1).is_some())
        .map(|k| after + k + 1)
}

fn effect(packet: &[u8], mut i: usize) -> Option<Position> {
    if packet.get(i) != Some(&0x01) {
        return None;
    }
    let flags = *packet.get(i + 1)?;
    i += 2;
    i += varint_len(packet, i)?;
    i += 4 + 8 + 8; // effect, duration, time
    i += varint_len(packet, i)?; // source
    i += varint_len(packet, i)?;
    if flags == 0x13 {
        i += 4;
    }
    position_at(packet, i + 1)
}

fn skill_target(packet: &[u8], i: usize) -> Option<Spotted> {
    let flags = *packet.get(i + 6)?;
    if flags & 0x02 == 0 {
        return None;
    }
    let target = read_varint(packet, i + 7);
    if target.length <= 0 {
        return None;
    }
    position_at(packet, i + 7 + target.length as usize + 4).map(|pos| Spotted::Entity(target.value, pos))
}

/// The way a mover faces, from its move record (`1A/1B/1C/3C 37`) — or a
/// spawn's (`41 36`, below): a `u16`
/// right after the spot, a full turn in 65,536 steps, counted as
/// `atan2(dy, dx)` on the map (x right, y down). Read off the capture of
/// 2026-11-18: Predator Saraswati's `0x078A` = 10.6° while it walked at 11°,
/// `0x47AC` = 100.8° at 101°, a player's `0xB293` = −108.9° at −109°.
/// Returns the entity and the heading in degrees (−180 – 180).
pub fn heading(packet: &[u8]) -> Option<(i32, f32)> {
    let length = read_varint(packet, 0);
    if length.length <= 0 {
        return None;
    }
    let at = length.length as usize;
    let op = packet.get(at..at + 2)?;
    // A spawn (`41 36 <entity> <u8> <u16> <u32> 00 02 <spot>`) has the way it
    // faces as an f32 in degrees right after the spot (Divine Auldor's tornado
    // spots, 2026-11-24: `00 00 8C 42` = 70°, every one a multiple of 20°,
    // each pointing into the arena — the way its tornado flies).
    if op == [0x41, 0x36] {
        let entity = read_varint(packet, at + 2);
        if entity.length <= 0 {
            return None;
        }
        let after = at + 2 + entity.length as usize;
        let spot = spawn_spot(packet, after)?;
        let b = packet.get(spot + 12..spot + 16)?;
        let deg = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        if !deg.is_finite() || deg.abs() > 360.0 {
            return None;
        }
        let deg = deg.rem_euclid(360.0);
        return Some((entity.value, if deg > 180.0 { deg - 360.0 } else { deg }));
    }
    if !matches!(op, [0x1A | 0x1B | 0x1C | 0x3C, 0x37]) {
        return None;
    }
    let entity = read_varint(packet, at + 2);
    if entity.length <= 0 {
        return None;
    }
    let after = at + 2 + entity.length as usize;
    // The spot sits one or two bytes on, as `parse` reads it.
    let spot = if position_at(packet, after + 1).is_some() { after + 1 } else if position_at(packet, after + 2).is_some() { after + 2 } else { return None };
    let b = packet.get(spot + 12..spot + 14)?;
    let turn = u16::from_le_bytes([b[0], b[1]]) as f32 * 360.0 / 65_536.0;
    Some((entity.value, if turn > 180.0 { turn - 360.0 } else { turn }))
}

/// A skill used at a target with no spot along (`02 38` without flags & 2):
/// caster, skill and target — a boss's frontal or targeted attack.
pub fn cast_target(packet: &[u8]) -> Option<(i32, u32, i32)> {
    let length = read_varint(packet, 0);
    if length.length <= 0 {
        return None;
    }
    let at = length.length as usize;
    if packet.get(at..at + 2)? != [0x02, 0x38] {
        return None;
    }
    let caster = read_varint(packet, at + 2);
    if caster.length <= 0 {
        return None;
    }
    let i = at + 2 + caster.length as usize;
    let b = packet.get(i + 1..i + 5)?;
    let skill = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    if packet.get(i + 6)? & 0x02 != 0 {
        return None;
    }
    let target = read_varint(packet, i + 7);
    (target.length > 0).then_some((caster.value, skill, target.value))
}

/// Whether the spot `parse` reads from this packet is where the entity is: a
/// move, a spawn, a map load or a teleport — not an effect's (`2A 38`) or a
/// skill target's (`02 38`) spot, which can be off (`combat::fight_track`).
pub fn is_exact(packet: &[u8]) -> bool {
    let length = read_varint(packet, 0);
    if length.length <= 0 {
        return false;
    }
    let at = length.length as usize;
    matches!(packet.get(at..at + 2), Some([0x1A | 0x1B | 0x1C | 0x3C, 0x37] | [0x41 | 0x21 | 0x23, 0x36]))
}

/// A skill cast at a spot (`02 38` with flags & 2): caster, skill, target and
/// the spot — for a fight's replay (an NPC's ground mechanic).
pub fn cast(packet: &[u8]) -> Option<(i32, u32, i32, Position)> {
    let length = read_varint(packet, 0);
    if length.length <= 0 {
        return None;
    }
    let at = length.length as usize;
    if packet.get(at..at + 2)? != [0x02, 0x38] {
        return None;
    }
    let caster = read_varint(packet, at + 2);
    if caster.length <= 0 {
        return None;
    }
    let i = at + 2 + caster.length as usize;
    let b = packet.get(i + 1..i + 5)?;
    let skill = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    match skill_target(packet, i)? {
        Spotted::Entity(target, pos) => Some((caster.value, skill, target, pos)),
        Spotted::You(_) => None,
    }
}

fn varint_len(packet: &[u8], i: usize) -> Option<usize> {
    let v = read_varint(packet, i);
    (v.length > 0).then_some(v.length as usize)
}

/// Three floats that can be a spot in the world: the maps span a few
/// kilometres either way, never close to 0 on both axes — anything else is
/// the wrong offset.
pub(crate) fn position_at(packet: &[u8], i: usize) -> Option<Position> {
    let f = |k: usize| packet.get(i + 4 * k..i + 4 * k + 4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let pos = Position { x: f(0)?, y: f(1)?, z: f(2)? };
    let plausible = |v: f32| v.is_finite() && v.abs() < 5_000_000.0;
    (plausible(pos.x) && plausible(pos.y) && plausible(pos.z) && pos.x.abs().max(pos.y.abs()) > 1_000.0).then_some(pos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heading_of_a_move() {
        // Predator Saraswati walking at 11° (2026-11-18 11:27:38), then a player at −109°.
        let (id, deg) = heading(&hex("181a37c6870100009f5cc4c6b3e407460068d8c58a07")).unwrap();
        assert_eq!(id, 17350);
        assert!((deg - 10.6).abs() < 0.1, "{deg}");
        let (_, deg) = heading(&hex("181a37fe1d00004844d6c658e10e47007b094793b2")).unwrap();
        assert!((deg + 108.9).abs() < 0.1, "{deg}");
        assert!(heading(&hex("1E2336000000000000A0CE8BC778648DC700E40D4604000000AB7B")).is_none());
    }

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    fn rounded(p: Position) -> (i32, i32, i32) {
        (p.x.round() as i32, p.y.round() as i32, p.z.round() as i32)
    }

    fn entity(packet: &str) -> (i32, (i32, i32, i32)) {
        match parse(&hex(packet)) {
            Some(Spotted::Entity(id, pos)) => (id, rounded(pos)),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_map_load_puts_you_where_its_zone_load_does() {
        // 2026-10-25, Verteron: the `23 36` 3.8 s later said the same spot.
        let load = parse(&hex("3421360D000000F20300002DF7420000000000A0CE8BC778648DC700E40D460000A0400200000000000000000000000000"));
        let put = parse(&hex("1E2336000000000000A0CE8BC778648DC700E40D4604000000AB7B"));
        assert!(matches!(load, Some(Spotted::You(_))));
        assert_eq!(load, put);
        // Not the zero where the spot's lead is: no spot.
        assert_eq!(parse(&hex("3421360D000000F20300002DF7420001000000A0CE8BC778648DC700E40D46")), None);
    }

    #[test]
    fn a_teleport_puts_you_somewhere() {
        let Some(Spotted::You(pos)) = parse(&hex("1e2336000000000000fd523848f344b4c70078724605000000c566")) else { panic!() };
        assert_eq!(rounded(pos), (188748, -92298, 15518));
    }

    #[test]
    fn an_effect_on_you_says_where_you_are() {
        // flags 0x13 (with the u32) and 0x11 (without).
        assert_eq!(
            entity("342a38fb6d0113c101c7890807b80b000000000000eebe6b6aa1010000fb6d12c70db400000b1922486f0faac700805346"),
            (14075, (165988, -87071, 13536))
        );
        assert_eq!(
            entity("302a38fb6d0111890202e1f505ffffffffffffffff8075d52abb030000fb6d01001e103848d89bb4c7c1267346"),
            (14075, (188480, -92472, 15562))
        );
    }

    #[test]
    fn a_skill_at_a_target_says_where_the_target_is() {
        assert_eq!(entity("260238fb6d006c27a800b102f78a03d64bd241b342224848e6a9c700885346df5f0100"), (50551, (166155, -86989, 13538)));
        // No spot (flags 0): nothing.
        assert_eq!(parse(&hex("190238fb6d000f27a800b300fb6dd64bd241df5f0100")), None);
    }

    #[test]
    fn moves_and_spawns_say_where_mobs_are() {
        // One byte before the spot, then two.
        assert_eq!(entity("1b1c37cfad0104a3bf1f482753a7c700044c4676a676a601").0, 22223);
        assert_eq!(entity("1b1c37cfad010503a3bf1f482753a7c700044c4676a676a6").0, 22223);
        let (_, pos) = entity("1b1c37cfad010503a3bf1f482753a7c700044c4676a676a6");
        assert_eq!(pos, (163583, -85670, 13057));
        let (_, pos) = entity("4c4136fe8603052000aba224000002fb5330488a9fb1c700d47f46984a60437f9f0194a70794a70764");
        assert_eq!(pos, (180560, -90943, 16373));
        // Season 2 (2026-12-16): the mask is four bytes, the spot two later.
        let (id, pos) = entity("4e4136c9df010420000000dd262d000002d822c2477c223e48005e8a4600000000000001e8cf01e8cf0164");
        assert_eq!((id, pos), (28617, (99398, 194698, 17711)));
        assert_eq!(heading(&hex("4e4136c9df010420000000dd262d000002d822c2477c223e48005e8a4600000000000001e8cf01e8cf0164")), Some((28617, 0.0)));
    }
}
