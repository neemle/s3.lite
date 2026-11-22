//! The statistics of the tiers over the last day: one bin per hour, moved forward with the clock, merged across nodes.

use chrono::Timelike;
use s3lite_time::Timestamp;
use s3lite_service_core::cmd::DailyAllTierStats;
use s3lite_service_core::cmd::LastDayTierStats;
use s3lite_types::reloc::usage_cache::TierStats;
use s3lite_admin_types as admin_types;
use s3lite_service_core::cmd::time_zero;
const NOON: i64 = 1_700_000_000 - 22 * 3600 - 13 * 60 - 20 + 12 * 3600;

fn at(offset_seconds: i64) -> Timestamp {
    Timestamp::from_unix(NOON + offset_seconds, 0).unwrap()
}

fn stats_of(size: u64) -> TierStats {
    TierStats { total_size: size, num_versions: 1, num_objects: 1 }
}

fn filled(updated_at: Timestamp) -> LastDayTierStats {
    let mut stats = LastDayTierStats { updated_at, ..Default::default() };
    for (hour, bin) in stats.bins.iter_mut().enumerate() {
        *bin = stats_of(hour as u64 + 1);
    }
    stats
}

fn sizes(stats: &LastDayTierStats) -> Vec<u64> {
    stats.bins.iter().map(|bin| bin.total_size).collect()
}

#[test]
fn the_noon_of_the_tests_is_hour_twelve() {
    assert_eq!(at(0).hour(), 12);
}

#[test]
fn within_the_hour_nothing_moves() {
    let mut stats = filled(at(0));
    stats.forward_to(at(3599));
    assert_eq!(stats.updated_at, at(0));
    assert_eq!(sizes(&stats), (1..=24).collect::<Vec<u64>>());
}

#[test]
fn the_hours_passed_since_the_last_update_are_cleared() {
    let mut stats = filled(at(0));
    stats.forward_to(at(3 * 3600));
    assert_eq!(stats.updated_at, at(3 * 3600));
    let expected: Vec<u64> = (0..24u64).map(|hour| if (13..=15).contains(&hour) { 0 } else { hour + 1 }).collect();
    assert_eq!(sizes(&stats), expected, "hours 13, 14 and 15 are cleared, hour 12 stays");
}

#[test]
fn a_day_or_more_clears_everything() {
    let mut stats = filled(at(0));
    stats.forward_to(at(24 * 3600));
    assert_eq!(stats.updated_at, at(24 * 3600));
    assert_eq!(sizes(&stats), vec![0; 24]);
}

#[test]
fn a_zero_time_means_now() {
    let mut stats = filled(at(0));
    stats.forward_to(time_zero());
    assert!(stats.updated_at > at(0));
    assert!((Timestamp::now() - stats.updated_at).num_seconds() < 60);
    assert_eq!(sizes(&stats), vec![0; 24], "the update is far beyond a day away");
}

#[test]
fn added_numbers_land_in_the_bin_of_the_current_hour() {
    let mut stats = LastDayTierStats { updated_at: Timestamp::now(), ..Default::default() };
    stats.add_stats(stats_of(10));
    stats.add_stats(stats_of(5));
    let hour = Timestamp::now().hour() as usize;
    assert_eq!((stats.bins[hour].total_size, stats.bins[hour].num_versions), (15, 2));
    assert_eq!(stats.bins.iter().map(|bin| bin.total_size).sum::<u64>(), 15);
}

#[test]
fn a_clone_is_independent_of_its_origin() {
    let origin = filled(at(0));
    let mut copy = origin.clone();
    copy.bins[0] = stats_of(1000);
    assert_eq!(origin.bins[0].total_size, 1);
    assert_eq!(copy.updated_at, origin.updated_at);
}

#[test]
fn merging_sums_the_bins_after_moving_the_older_side_forward() {
    let newer = filled(at(2 * 3600));
    let older = filled(at(0));
    let merged = newer.merge(older.clone());
    assert_eq!(merged.updated_at, at(2 * 3600));
    assert_eq!(merged.bins[0].total_size, 2, "hour 0 is not cleared on either side");
    assert_eq!(merged.bins[13].total_size, 14, "hour 13 of the older side was cleared by the move");
    let flipped = older.merge(newer);
    assert_eq!(flipped.updated_at, at(2 * 3600));
    assert_eq!(sizes(&flipped), sizes(&merged), "the order of the sides does not matter");
}

#[test]
fn the_stats_of_all_tiers_merge_by_tier_name() {
    let mut all = DailyAllTierStats::default();
    all.insert("COLD".to_string(), filled(at(0)));
    let mut other = DailyAllTierStats::default();
    other.insert("COLD".to_string(), filled(at(0)));
    other.insert("WARM".to_string(), filled(at(0)));
    all.merge(&other);
    assert_eq!(all["COLD"].bins[0].total_size, 2);
    assert_eq!(all["WARM"].bins[0].total_size, 1, "a tier only the other side knows is taken over");
}

#[test]
fn tier_infos_take_the_daily_numbers_of_their_tier() {
    let mut all = DailyAllTierStats::default();
    all.insert("COLD".to_string(), filled(at(0)));
    let infos = vec![
        admin_types::TierInfo { name: "COLD".to_string(), ..Default::default() },
        admin_types::TierInfo { name: "IDLE".to_string(), ..Default::default() },
    ];
    let infos = all.add_to_tier_info(infos);
    assert_eq!(infos[0].daily_stats.bins[23].total_size, 24);
    assert_eq!(infos[0].daily_stats.updated_at, at(0));
    assert_eq!(infos[1].daily_stats.bins[23].total_size, 0, "a tier without numbers keeps its zeros");
}
