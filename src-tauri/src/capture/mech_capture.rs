//! Boss-fight captures for GuildHub's mechanic research.
//!
//! GuildHub asks for a few raw recordings of a boss when its mechanic catalog
//! still lacks one (`POST /v1/capture` in `tools/gh_engine.rs`). The engine
//! then keeps, in memory only, the frames of an allow-list of server combat
//! opcodes: spawns, deaths, stats, moves, casts, hits and abnormals. No chat,
//! no names (the player spawn `45 36` and your own record `33 36` are not on
//! the list), no inventory, nothing you send. When a fight with an asked-for
//! boss is saved, the frames from 10 s before the pull to 5 s after its end
//! are written to `mech-captures/<fight id>.txt.gz` as `ms|HEX` lines.
//!
//! The list is fixed here: the server may name bosses and dungeons, not
//! opcodes.

use std::collections::VecDeque;

/// Opcodes kept, as `[type, family]`.
pub const ALLOWED: &[[u8; 2]] = &[
    // 36: map load, spawn, death, despawn, all stats, stats changed.
    [0x21, 0x36],
    [0x41, 0x36],
    [0x42, 0x36],
    [0x47, 0x36],
    [0x49, 0x36],
    [0x4A, 0x36],
    // 37: moves.
    [0x1A, 0x37],
    [0x1B, 0x37],
    [0x1C, 0x37],
    [0x1E, 0x37],
    [0x1F, 0x37],
    [0x20, 0x37],
    [0x24, 0x37],
    [0x25, 0x37],
    [0x28, 0x37],
    [0x29, 0x37],
    [0x2A, 0x37],
    [0x2B, 0x37],
    [0x2E, 0x37],
    [0x2F, 0x37],
    [0x3C, 0x37],
    // 38: casts, hits, abnormals added/changed/removed.
    [0x02, 0x38],
    [0x04, 0x38],
    [0x05, 0x38],
    [0x2A, 0x38],
    [0x2B, 0x38],
    [0x2C, 0x38],
    // 8D: your HP/MP.
    [0x00, 0x8D],
];

/// Before the pull and after the fight's end.
pub const LEAD_MS: i64 = 10_000;
pub const TAIL_MS: i64 = 5_000;
/// The memory kept while armed: the last 20 minutes, at most 48 MB of frames.
pub const KEEP_MS: i64 = 20 * 60_000;
pub const KEEP_BYTES: usize = 48 << 20;
/// A written capture is cut off here (the server takes up to 8 MB gzipped).
pub const MAX_FRAMES: usize = 400_000;

/// The frame's opcode when it is on the allow-list.
pub fn allowed(frame: &[u8], length_bytes: usize) -> bool {
    frame.get(length_bytes..length_bytes + 2).is_some_and(|op| ALLOWED.iter().any(|a| a == op))
}

/// The frames kept while armed.
#[derive(Default)]
pub struct Recorder {
    frames: VecDeque<(i64, Vec<u8>)>,
    bytes: usize,
}

impl Recorder {
    pub fn push(&mut self, at_ms: i64, frame: &[u8]) {
        self.bytes += frame.len();
        self.frames.push_back((at_ms, frame.to_vec()));
        while let Some((t, f)) = self.frames.front() {
            if self.bytes <= KEEP_BYTES && *t >= at_ms - KEEP_MS {
                break;
            }
            self.bytes -= f.len();
            self.frames.pop_front();
        }
    }

    pub fn clear(&mut self) {
        self.frames.clear();
        self.bytes = 0;
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// The frames of a fight's window, `ms|HEX` lines with ms from `start_ms - LEAD_MS`.
    pub fn window(&self, start_ms: i64, end_ms: i64) -> Vec<String> {
        let from = start_ms - LEAD_MS;
        let to = end_ms + TAIL_MS;
        self.frames
            .iter()
            .filter(|(t, _)| (from..=to).contains(t))
            .take(MAX_FRAMES)
            .map(|(t, f)| format!("{}|{}", t - from, hex(f)))
            .collect()
    }
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 15) as usize] as char);
    }
    out
}

/// What the file's first lines say (`# key=value`).
pub struct Header {
    pub fight_id: String,
    pub boss_code: i32,
    pub dungeon_id: i32,
    pub start_ms: i64,
    pub duration_ms: i64,
    pub killed: bool,
    pub local_actor_id: Option<i32>,
    pub boss_id: i32,
}

/// The capture file's text.
pub fn render(header: &Header, lines: &[String]) -> String {
    let mut out = format!(
        "# guildhub-mech-capture v=1\n# fight={}\n# boss={}\n# dungeon={}\n# bossId={}\n# you={}\n# lead={}\n# duration={}\n# killed={}\n# frames={}\n",
        header.fight_id,
        header.boss_code,
        header.dungeon_id,
        header.boss_id,
        header.local_actor_id.unwrap_or(0),
        LEAD_MS,
        header.duration_ms,
        u8::from(header.killed),
        lines.len()
    );
    for line in lines {
        out.push_str(line);
        out.push('\n');
    }
    out
}

#[cfg(feature = "desktop")]
pub fn gzip(text: &str) -> std::io::Result<Vec<u8>> {
    use std::io::Write;
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    enc.write_all(text.as_bytes())?;
    enc.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(op: [u8; 2]) -> Vec<u8> {
        vec![0x05, op[0], op[1], 0xAA, 0xBB]
    }

    #[test]
    fn keeps_only_listed_opcodes() {
        assert!(allowed(&frame([0x04, 0x38]), 1));
        assert!(allowed(&frame([0x1C, 0x37]), 1));
        assert!(!allowed(&frame([0x45, 0x36]), 1), "player spawn carries names");
        assert!(!allowed(&frame([0x33, 0x36]), 1), "your own record carries your name");
        assert!(!allowed(&frame([0x1B, 0x56]), 1), "inventory");
        assert!(!allowed(&[0x05], 1));
    }

    #[test]
    fn window_cuts_lead_and_tail() {
        let mut r = Recorder::default();
        for t in [0, 50_000, 60_000, 90_000, 96_000, 100_000] {
            r.push(t, &frame([0x04, 0x38]));
        }
        let lines = r.window(60_000, 90_000);
        assert_eq!(lines.len(), 3);
        assert!(lines[0].starts_with("0|05"));
        assert!(lines[2].starts_with("40000|"));
    }

    #[test]
    fn forgets_old_frames() {
        let mut r = Recorder::default();
        r.push(0, &frame([0x04, 0x38]));
        r.push(KEEP_MS + 1, &frame([0x04, 0x38]));
        assert_eq!(r.len(), 1);
    }

    #[test]
    fn renders_header() {
        let header = Header { fight_id: "f1".into(), boss_code: 7, dungeon_id: 3, start_ms: 0, duration_ms: 1000, killed: true, local_actor_id: Some(9), boss_id: 44 };
        let text = render(&header, &["0|00".into()]);
        assert!(text.starts_with("# guildhub-mech-capture v=1\n# fight=f1\n# boss=7\n"));
        assert!(text.contains("# killed=1\n# frames=1\n0|00\n"));
    }
}
