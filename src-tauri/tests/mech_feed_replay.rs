//! Replays a capture at its own times and writes the `mech` events it makes
//! (`combat::mech_feed`), one JSON per line — what the Companion's mechanic
//! overlay is tested with.
//!
//!   A2_MECH_CAPTURE=<capture> A2_MECH_OUT=<file> cargo test --test mech_feed_replay -- --nocapture
//!
//! Takes the meter's own packet logs (`<rfc3339>|<stream>|<hex>`) and the
//! mechanic captures (`# guildhub-mech-capture`, one frame per line). The latter start in the fight: no map load, so the dungeon is
//! set from the header.

use std::collections::HashMap;
use std::io::Write;
use std::sync::Arc;

use a2tools_dps_meter_lib::capture::packet_accumulator::PacketAccumulator;
use a2tools_dps_meter_lib::capture::stream_processor::StreamProcessor;
use a2tools_dps_meter_lib::clock;
use a2tools_dps_meter_lib::combat::data_storage::DataStorage;
use a2tools_dps_meter_lib::combat::mech_feed::MechFeed;
use a2tools_dps_meter_lib::i18n::lookup::{NpcLookup, SkillLookup};

fn decode_hex(hex: &str) -> Option<Vec<u8>> {
    if !hex.len().is_multiple_of(2) {
        return None;
    }
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok()).collect()
}

#[test]
fn a_capture_tells_the_mechanics() {
    let Ok(path) = std::env::var("A2_MECH_CAPTURE") else {
        eprintln!("A2_MECH_CAPTURE unset — skipping");
        return;
    };
    let storage = Arc::new(DataStorage::new());
    let mut processor = StreamProcessor::new(storage.clone(), Arc::new(SkillLookup::new()), Arc::new(NpcLookup::new()));
    let text = std::fs::read_to_string(&path).expect("capture readable");
    let mut out = std::env::var("A2_MECH_OUT").ok().map(|p| std::io::BufWriter::new(std::fs::File::create(p).expect("output")));
    let mut streams: HashMap<String, PacketAccumulator> = HashMap::new();
    let mut feed = MechFeed::default();
    let single = text.starts_with("# guildhub-mech-capture");
    let (mut next, mut events, mut casts) = (0i64, 0, 0);
    // A mechanic capture starts after the boss's spawn: who he is stands in the header.
    let header = |key: &str| text.lines().take_while(|l| l.starts_with('#')).find_map(|l| l.strip_prefix(key)?.parse::<i32>().ok());
    if let (Some(id), Some(code)) = (header("# bossId="), header("# boss=")) {
        storage.append_mob(id, code);
        storage.register_boss(id);
        // His full HP was in the spawn too. Without it the first reading passes for full, which for Ludra comes minutes in.
        if let Some(max) = std::env::var("A2_MECH_MAX_HP").ok().and_then(|v| v.parse().ok()) {
            storage.append_mob_hp(id, max);
        }
    }
    for line in text.lines() {
        if let Some(id) = line.strip_prefix("# dungeon=").and_then(|v| v.parse().ok()) {
            storage.set_current_dungeon(id);
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (at, key, hex) = if single {
            let Some((at, hex)) = line.split_once('|') else { continue };
            (at.parse::<i64>().ok().map(|t| 1_800_000_000_000 + t), "", hex)
        } else {
            let mut parts = line.splitn(3, '|');
            let (Some(at), Some(key), Some(hex)) = (parts.next(), parts.next(), parts.next()) else { continue };
            (chrono::DateTime::parse_from_rfc3339(at).ok().map(|t| t.timestamp_millis()), key, hex)
        };
        let (Some(at), Some(bytes)) = (at, decode_hex(hex)) else { continue };
        // The feed looks every 50 ms.
        if next == 0 {
            next = at;
        }
        if at - next > 60_000 {
            next = at - 60_000;
        }
        while next <= at {
            clock::set_override(Some(next));
            if let Some(json) = feed.tick(&storage, next) {
                events += 1;
                casts += serde_json::from_str::<serde_json::Value>(&json).unwrap()["casts"].as_array().map_or(0, |c| c.len());
                if let Some(out) = &mut out {
                    writeln!(out, "{json}").expect("written");
                }
            }
            next += 50;
        }
        clock::set_override(Some(at));
        let acc = streams.entry(key.to_string()).or_insert_with(PacketAccumulator::new);
        acc.append(&bytes);
        let consumed = processor.consume_stream(acc.snapshot());
        if consumed > 0 {
            acc.discard_bytes(consumed);
        }
    }
    clock::set_override(None);
    println!("{events} events, {casts} casts");
    assert!(casts > 0);
}
