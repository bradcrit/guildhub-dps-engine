//! Your PvP kills on a real capture.
//!
//! `packets_20261018_212409.txt` (A2_KILL_CAPTURE), 2026-10-18: the meter
//! starts with Bradcrit already in the Abyss — no self record, so no faction,
//! until he leaves; the engine has the one he had last time (factions.json,
//! 2 since 17:01 that day), as here. He kills Yasiumaru (21:25:25, his hit the last before
//! HP 0) and Morgulia (21:25:38, another player's 75 and then his 522).

use std::sync::Arc;

use a2tools_dps_meter_lib::capture::packet_accumulator::PacketAccumulator;
use a2tools_dps_meter_lib::capture::stream_processor::StreamProcessor;
use a2tools_dps_meter_lib::combat::data_storage::DataStorage;
use a2tools_dps_meter_lib::i18n::lookup::{NpcLookup, SkillLookup};
use a2tools_dps_meter_lib::share::read_capture;

#[test]
fn both_kills_in_the_abyss_with_the_last_hit_yours() {
    let Ok(path) = std::env::var("A2_KILL_CAPTURE") else {
        eprintln!("A2_KILL_CAPTURE unset; skipping");
        return;
    };
    let storage = Arc::new(DataStorage::new());
    let mut processor =
        StreamProcessor::new(storage.clone(), Arc::new(SkillLookup::new()), Arc::new(NpcLookup::new()));
    storage.guess_self_faction(2);
    let mut acc = PacketAccumulator::new();
    let mut in_sight = 0;
    for p in read_capture(std::path::Path::new(&path)).unwrap() {
        a2tools_dps_meter_lib::clock::set_override(Some(p.captured_at_ms));
        processor.set_override_timestamp(Some(p.captured_at_ms));
        acc.append(&p.bytes);
        let used = processor.consume_stream(acc.snapshot());
        if used > 0 {
            acc.discard_bytes(used);
        }
        in_sight = in_sight.max(storage.nearby_enemies().len());
    }
    let kills = storage.pvp_kills();
    a2tools_dps_meter_lib::clock::set_override(None);

    assert!(in_sight > 0, "enemies in sight, though no self record named the faction");
    let rows: Vec<_> = kills.iter().map(|k| (k.name.as_str(), k.killing_blow)).collect();
    assert_eq!(rows, [("Yasiumaru", true), ("Morgulia", true)], "{kills:#?}");
    assert!(kills.iter().all(|k| k.damage > 0 && k.total >= k.damage));
}

/// `packets_20261218_082951.txt` (A2_KILL_S2_CAPTURE), 2026-12-18: the meter
/// starts with Bradcrit (2313) in the Abyss, in a pairing of one race (2312
/// against 2313). He kills Lenidia (08:33:24, in no legion, so no server) and
/// Dappster (08:35:20), and mobs; Abyss Points and ranking points rise with
/// them. With the server he had last time, and without (a first start).
#[test]
fn kills_and_points_of_a_meter_started_in_a_pairing_of_one_race() {
    let Ok(path) = std::env::var("A2_KILL_S2_CAPTURE") else {
        eprintln!("A2_KILL_S2_CAPTURE unset; skipping");
        return;
    };
    for server in [Some(2313), None] {
        let storage = Arc::new(DataStorage::new());
        let mut processor =
            StreamProcessor::new(storage.clone(), Arc::new(SkillLookup::new()), Arc::new(NpcLookup::new()));
        storage.guess_self_faction(2);
        if let Some(server) = server {
            storage.guess_self_server(server);
        }
        let mut acc = PacketAccumulator::new();
        for p in read_capture(std::path::Path::new(&path)).unwrap() {
            a2tools_dps_meter_lib::clock::set_override(Some(p.captured_at_ms));
            processor.set_override_timestamp(Some(p.captured_at_ms));
            acc.append(&p.bytes);
            let used = processor.consume_stream(acc.snapshot());
            if used > 0 {
                acc.discard_bytes(used);
            }
        }
        let kills = storage.pvp_kills();
        let points: Vec<_> = storage.kda_since(0).unwrap().1.iter().filter_map(|e| e.amount).collect();
        let ranks: Vec<_> = storage.ranking_points().1.iter().map(|c| c.change).collect();
        a2tools_dps_meter_lib::clock::set_override(None);

        let rows: Vec<_> = kills.iter().map(|k| (k.name.as_str(), k.killing_blow)).collect();
        assert_eq!(rows, [("Lenidia", true), ("Dappster", true)], "server {server:?}: {kills:#?}");
        assert!(kills.iter().all(|k| k.damage > 0 && k.total >= k.damage));
        assert_eq!(points, [210, 32, 206]);
        assert_eq!(ranks, [200, 30, 196]);
    }
}

/// `packets_20261230_134442.txt` (A2_KILL_MIDDLE_CAPTURE), 2026-12-30, the day
/// Middle Reshanta (map 22) opened: Bradcrit (2313, against 2314) kills Malefic
/// there (13:56:01). A kill there is one in the Abyss, as in Lower Reshanta.
#[test]
fn a_kill_in_middle_reshanta_is_one_in_the_abyss() {
    let Ok(path) = std::env::var("A2_KILL_MIDDLE_CAPTURE") else {
        eprintln!("A2_KILL_MIDDLE_CAPTURE unset; skipping");
        return;
    };
    let storage = Arc::new(DataStorage::new());
    let mut processor =
        StreamProcessor::new(storage.clone(), Arc::new(SkillLookup::new()), Arc::new(NpcLookup::new()));
    let mut acc = PacketAccumulator::new();
    for p in read_capture(std::path::Path::new(&path)).unwrap() {
        a2tools_dps_meter_lib::clock::set_override(Some(p.captured_at_ms));
        processor.set_override_timestamp(Some(p.captured_at_ms));
        acc.append(&p.bytes);
        let used = processor.consume_stream(acc.snapshot());
        if used > 0 {
            acc.discard_bytes(used);
        }
    }
    let kills = storage.pvp_kills();
    let in_abyss = storage.in_abyss();
    a2tools_dps_meter_lib::clock::set_override(None);

    let rows: Vec<_> = kills.iter().map(|k| (k.name.as_str(), k.killing_blow, k.abyss)).collect();
    assert_eq!(rows, [("Malefic", true, true)], "{kills:#?}");
    assert!(in_abyss, "still there when the capture ends");
}
