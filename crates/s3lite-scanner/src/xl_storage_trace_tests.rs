//! The numbers of an object the scanner trace holds, and the tier an object version is counted for.
use super::*;
use s3lite_types::reloc::usage_cache::ReplTargetSizeSummary;

#[test]
fn the_trace_of_an_object_names_only_the_numbers_that_are_not_zero() {
    let mut quiet = HashMap::new();
    trace_summary(&mut quiet, 0, &SizeSummary::default());
    assert_eq!(quiet.keys().map(String::as_str).collect::<Vec<_>>(), ["size"]);

    let target = ReplTargetSizeSummary { replicated_size: 1, replicated_count: 2, failed_count: 3, failed_size: 4, pending_count: 5, pending_size: 6 };
    let idle = ReplTargetSizeSummary::default();
    let summary = SizeSummary { total_size: 9, versions: 3, failed_count: 1, failed_size: 10, pending_count: 2, pending_size: 20, repl_target_stats: HashMap::from([("busy".to_string(), target), ("idle".to_string(), idle)]), ..Default::default() };
    let mut busy = HashMap::new();
    trace_summary(&mut busy, 2, &summary);
    let names: std::collections::BTreeSet<&str> = busy.keys().map(String::as_str).collect();
    assert_eq!(names, ["free-versions", "repl-count-busy", "repl-count-idle", "repl-failed", "repl-failed-busy", "repl-pending", "repl-pending-busy", "repl-size-busy", "repl-size-idle", "size", "versions"].into_iter().collect());
    assert_eq!(busy["repl-failed-busy"], "3 versions, 4 bytes");
}

#[test]
fn a_version_without_a_storage_class_counts_for_the_standard_one_and_a_tiered_one_for_its_tier() {
    let mut summary = SizeSummary::default();
    summary.tiers.insert(storageclass::STANDARD.to_string(), TierStats::default());
    summary.tiers.insert("COLD".to_string(), TierStats::default());
    let plain = ObjectInfo { size: 5, ..Default::default() };
    account_version(&mut summary, &plain, 5, 5);
    assert_eq!(summary.tiers[storageclass::STANDARD].num_versions, 1);
    let mut tiered = ObjectInfo { size: 7, ..Default::default() };
    tiered.transitioned_object.status = lifecycle::TRANSITION_COMPLETE.to_string();
    tiered.transitioned_object.tier = "COLD".to_string();
    account_version(&mut summary, &tiered, 7, 7);
    assert_eq!(summary.tiers["COLD"].num_versions, 1);
    // delete markers and free versions are counted, but not for a tier; a class the summary does not know is not counted at all
    let marker = ObjectInfo { delete_marker: true, version_id: "v1".to_string(), ..Default::default() };
    account_version(&mut summary, &marker, 0, 0);
    let free = ObjectInfo { transitioned_object: s3lite_types::cmd::TransitionedObject { free_version: true, ..Default::default() }, ..Default::default() };
    account_version(&mut summary, &free, 3, 3);
    let unknown = ObjectInfo { storage_class: "ARCHIVE".to_string(), version_id: "v2".to_string(), size: 4, ..Default::default() };
    account_version(&mut summary, &unknown, 4, 8);
    assert_eq!((summary.delete_markers, summary.versions, summary.total_size), (1, 1, 5 + 7 + 0 + 3 + 4));
    assert!(!summary.tiers.contains_key("ARCHIVE"));
}

#[test]
fn tier_trace_reports_bytes_and_versions_for_each_configured_storage_tier() {
    let mut report = HashMap::new();
    let summary = SizeSummary {
        tiers: HashMap::from([("ARCHIVE".into(), TierStats { total_size: 37, num_versions: 3, ..Default::default() })]),
        ..Default::default()
    };
    trace_summary(&mut report, 0, &summary);
    assert_eq!(report["tier-size-ARCHIVE"], "37");
    assert_eq!(report["tier-versions-ARCHIVE"], "3");
}
