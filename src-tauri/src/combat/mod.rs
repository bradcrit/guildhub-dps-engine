pub mod arena;
pub mod data_storage;
pub mod death_recap;
pub mod dps_calculator;
pub mod entry_ledger;
pub mod fight_buffs;
pub mod fight_track;
pub mod hit_feed;
pub mod mech_feed;
pub mod kda;
pub mod nearby_players;
pub mod ping_tracker;
pub mod ranking_points;
pub mod skill_timers;
pub mod stagger;

// Owns the capture threads and the tokio channel they feed.
#[cfg(feature = "desktop")]
pub mod capture_dispatcher;
