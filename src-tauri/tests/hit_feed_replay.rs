//! Replays a packet capture at its own times and prints the skill feed it
//! makes (`combat::hit_feed`): each line once, with what it added up to.
//!
//! What it checks: no hit is counted twice or on two lines — the lines
//! together never say more than you dealt.
//!
//!   A2_SKILLS_CAPTURE=<capture> cargo test --test hit_feed_replay -- --nocapture

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use a2tools_dps_meter_lib::capture::packet_accumulator::PacketAccumulator;
use a2tools_dps_meter_lib::capture::stream_processor::StreamProcessor;
use a2tools_dps_meter_lib::clock;
use a2tools_dps_meter_lib::combat::data_storage::DataStorage;
use a2tools_dps_meter_lib::i18n::lookup::{NpcLookup, SkillLookup};

fn decode_hex(hex: &str) -> Option<Vec<u8>> {
    if !hex.len().is_multiple_of(2) {
        return None;
    }
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok()).collect()
}

#[test]
fn a_capture_feeds_the_skill_feed() {
    let Ok(path) = std::env::var("A2_SKILLS_CAPTURE") else {
        eprintln!("A2_SKILLS_CAPTURE unset — skipping");
        return;
    };
    let storage = Arc::new(DataStorage::new());
    storage.want_own_hits(true);
    let mut processor = StreamProcessor::new(storage.clone(), Arc::new(SkillLookup::new()), Arc::new(NpcLookup::new()));
    let text = std::fs::read_to_string(&path).expect("capture readable");
    let mut streams: HashMap<String, PacketAccumulator> = HashMap::new();
    let (mut rev, mut lines) = (0, BTreeMap::new());
    let mut dealt = 0;
    for line in text.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(3, '|');
        let (Some(at), Some(key), Some(hex)) = (parts.next(), parts.next(), parts.next()) else { continue };
        let Ok(at) = chrono::DateTime::parse_from_rfc3339(at) else { continue };
        let Some(bytes) = decode_hex(hex) else { continue };
        clock::set_override(Some(at.timestamp_millis()));
        let acc = streams.entry(key.to_string()).or_insert_with(PacketAccumulator::new);
        acc.append(&bytes);
        let consumed = processor.consume_stream(acc.snapshot());
        if consumed > 0 {
            acc.discard_bytes(consumed);
        }
        dealt += storage.take_own_hits().iter().filter(|h| !h.heal && !h.incoming).map(|h| h.damage).sum::<i64>();
        if let Some((next, now)) = storage.hit_feed_since(rev) {
            rev = next;
            lines.extend(now.into_iter().map(|l| (l.id, l)));
        }
    }
    clock::set_override(None);

    for l in lines.values() {
        println!(
            "{} {} {:>8} in {}{}{}{}",
            l.at,
            l.skill,
            l.damage,
            l.hits,
            if l.crit { " crit" } else { "" },
            if l.basic { " basic" } else { "" },
            if l.proc { " proc" } else { "" },
        );
    }
    let shown: i64 = lines.values().map(|l| l.damage).sum();
    println!("{} lines, {shown} of {dealt} damage", lines.len());
    assert!(shown <= dealt);
}
