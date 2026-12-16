//! The statistics of the warm tiers: the requests counted per tier and the last day of what was moved there.

use std::time::Duration;

use s3lite_admin_types::TierInfo;
use s3lite_metrics_types::{DailyAllTierStats, LastDayTierStats, TIER_REQUESTS_SUCCESS, TierMetrics};
use s3lite_time::Timestamp;
use s3lite_types::reloc::usage_cache::TierStats;

const HOUR: i64 = 3600;

fn one(size: u64) -> TierStats {
    TierStats {
        total_size: size,
        num_versions: 1,
        num_objects: 1,
    }
}

/// Statistics updated at the hour of the first day, with something in every bin.
fn full(hour: i64) -> LastDayTierStats {
    LastDayTierStats {
        updated_at: Timestamp::from_secs_nanos(hour * HOUR, 0),
        bins: std::array::from_fn(|_| one(1)),
    }
}

fn filled(stats: &LastDayTierStats) -> usize {
    stats.bins.iter().filter(|bin| bin.total_size > 0).count()
}

#[test]
fn moving_forward_clears_the_hours_in_between() {
    let mut stats = full(25);
    stats.forward_to(Timestamp::from_secs_nanos(25 * HOUR + 60, 0));
    assert_eq!(filled(&stats), 24);
    stats.forward_to(Timestamp::from_secs_nanos(28 * HOUR, 0));
    assert_eq!(filled(&stats), 21);
    stats.forward_to(Timestamp::from_secs_nanos(60 * HOUR, 0));
    assert_eq!(filled(&stats), 0);
    let mut old = full(25);
    old.forward_to(Timestamp::default());
    assert_eq!(filled(&old), 0, "no time given: up to now");
}

#[test]
fn merging_takes_the_later_time_either_way() {
    let (earlier, later) = (full(25), full(27));
    for merged in [earlier.merge(later.clone()), later.merge(earlier.clone())] {
        assert_eq!(merged.updated_at, later.updated_at);
        let total: u64 = merged.bins.iter().map(|bin| bin.total_size).sum();
        assert_eq!(total, 46, "two of the hours of the earlier one are over");
    }
}

#[test]
fn the_day_of_every_tier_is_added_to_its_description() {
    let mut fresh = LastDayTierStats::default();
    fresh.add_stats(one(5));
    assert_eq!(filled(&fresh), 1);
    let mut all = DailyAllTierStats::default();
    all.insert("COLD".to_string(), fresh);
    let mut other = DailyAllTierStats::default();
    other.merge(&all);
    assert_eq!(other.len(), 1);
    let named = |name: &str| TierInfo {
        name: name.to_string(),
        ..TierInfo::default()
    };
    let described = other.add_to_tier_info(vec![named("COLD"), named("UNKNOWN")]);
    let moved: Vec<u64> = described
        .iter()
        .map(|tier| tier.daily_stats.bins.iter().map(|bin| bin.total_size).sum())
        .collect();
    assert_eq!(moved, [5, 0]);
}

#[tokio::test]
async fn requests_are_reported_per_tier() {
    let options = s3lite_promkit::HistogramOpts::new("latency", "Latency").buckets(vec![1.0]);
    let metrics = TierMetrics {
        rw_mutex: Default::default(),
        requests_count: Default::default(),
        histogram: s3lite_promkit::HistogramVec::new(options, &["tier"]).expect("a histogram"),
    };
    metrics.observe("COLD", Duration::from_millis(10));
    metrics.log_success("COLD");
    metrics.log_success("COLD");
    metrics.log_failure("COLD");
    let report = metrics.report().await;
    let successes = report
        .iter()
        .find(|metric| metric.description.name == TIER_REQUESTS_SUCCESS);
    assert_eq!(successes.expect("counted").value, 2.0);
}
