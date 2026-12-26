//! What a gathering's start said against what came of it, and the rounds left
//! of the nodes gathered, off a capture. Run with
//! `A2_GATHER_CAPTURE=<packets_*.txt> cargo test --test gather_replay --
//! --nocapture` (several: `;` between). 2026-12-26 00:42: every round came out
//! as its start said (plain, a grade up, two up, the bonus).

use std::sync::Arc;

use parking_lot::Mutex;

use a2tools_dps_meter_lib::capture::gather_round::{self, Outcome};
use a2tools_dps_meter_lib::capture::packet_accumulator::PacketAccumulator;
use a2tools_dps_meter_lib::capture::stream_processor::StreamProcessor;
use a2tools_dps_meter_lib::capture::{frame_tap, gathering};
use a2tools_dps_meter_lib::combat::data_storage::DataStorage;
use a2tools_dps_meter_lib::i18n::lookup::{NpcLookup, SkillLookup};
use a2tools_dps_meter_lib::share::read_capture;

#[test]
fn starts_say_the_results() {
    let Ok(paths) = std::env::var("A2_GATHER_CAPTURE") else { return };
    let (mut rounds, mut wrong) = (0, 0);
    for path in paths.split(';') {
        let storage = Arc::new(DataStorage::new());
        // The last start, and each round: its start and result.
        let seen = Arc::new(Mutex::new((None, Vec::new())));
        {
            let seen = seen.clone();
            frame_tap::set(Some(Arc::new(move |packet: &[u8]| {
                let mut seen = seen.lock();
                if let Some(start) = gathering::start(packet) {
                    seen.0 = Some(start);
                } else if let Some(result) = gather_round::read(packet) {
                    if let Some(start) = seen.0.take().filter(|s| s.node as i32 == result.node) {
                        seen.1.push((start, result));
                    }
                }
            })));
        }
        let mut processor = StreamProcessor::new(storage.clone(), Arc::new(SkillLookup::new()), Arc::new(NpcLookup::new()));
        let mut acc = PacketAccumulator::new();
        let mut nodes = Vec::new();
        for p in read_capture(std::path::Path::new(path)).unwrap() {
            a2tools_dps_meter_lib::clock::set_override(Some(p.captured_at_ms));
            processor.set_override_timestamp(Some(p.captured_at_ms));
            acc.append(&p.bytes);
            let used = processor.consume_stream(acc.snapshot());
            if used > 0 {
                acc.discard_bytes(used);
            }
            let now: Vec<_> = storage.gather_nodes().iter().map(|(code, pos, left)| (*code, (pos.x / 100.0) as i32, (pos.y / 100.0) as i32, *left)).collect();
            if now != nodes {
                let time = chrono::DateTime::from_timestamp_millis(p.captured_at_ms).unwrap().format("%H:%M:%S");
                for n in now.iter().filter(|n| n.3 < 3 && !nodes.contains(n)) {
                    eprintln!("{time} UTC node {} at ({}, {}): {} left", n.0, n.1, n.2, n.3);
                }
                nodes = now;
            }
        }
        eprintln!("you: {:?}, gathering since {:?}", storage.local_player_id(), storage.gathering_since());
        frame_tap::set(None);
        a2tools_dps_meter_lib::clock::set_override(None);
        for (start, result) in &seen.lock().1 {
            let failed = result.outcome == Outcome::Failed;
            let right = start.fails() == failed
                && (failed || (start.grades_up() > 0) == (result.outcome == Outcome::Better) && start.plentiful == (result.bonus > 0));
            rounds += 1;
            wrong += usize::from(!right);
            eprintln!("{} flags {:#04x} round {}: {} up, bonus {} -> {} {} x{} (bonus {})", if right { "ok " } else { "BAD" }, start.flags, start.round, start.grades_up(), start.plentiful, result.outcome.as_str(), result.item, result.count, result.bonus);
        }
    }
    eprintln!("{rounds} rounds, {wrong} not as their start said");
    assert_eq!(wrong, 0);
}
