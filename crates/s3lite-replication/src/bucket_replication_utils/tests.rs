//! The replication state bookkeeping: statuses of the targets of an object version, the decision strings and the resync
//! status of a bucket.
use super::*;
use crate::*;
use crate::cmd::{REPLICATE_ALL, REPLICATE_METADATA, REPLICATE_NONE, target_reset_header};
use crate::internal::bucket::replication;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;

fn target(arn: &str, status: &replication::StatusType, purge: &VersionPurgeStatusType) -> ReplicatedTargetInfo {
    ReplicatedTargetInfo { arn: arn.to_string(), replication_status: status.clone(), version_purge_status: purge.clone(), ..Default::default() }
}

fn infos(targets: Vec<ReplicatedTargetInfo>) -> ReplicatedInfos {
    ReplicatedInfos { replication_time_stamp: Timestamp::default(), targets }
}

#[test]
fn the_replication_status_of_an_object_is_failed_when_any_target_failed_and_completed_when_all_are() {
    let none = VersionPurgeStatusType::default();
    assert_eq!(infos(Vec::new()).replication_status(), replication::StatusType(String::new()));
    let completed = infos(vec![target("a", &replication::COMPLETED, &none), target("b", &replication::COMPLETED, &none)]);
    assert_eq!(completed.replication_status(), *replication::COMPLETED);
    let pending = infos(vec![target("a", &replication::COMPLETED, &none), target("b", &replication::PENDING, &none)]);
    assert_eq!(pending.replication_status(), *replication::PENDING);
    let failed = infos(vec![target("a", &replication::FAILED, &none), target("b", &replication::COMPLETED, &none)]);
    assert_eq!(failed.replication_status(), *replication::FAILED);
}

#[test]
fn the_internal_status_strings_list_the_named_targets_only() {
    let none = VersionPurgeStatusType::default();
    let mixed = infos(vec![target("arn1", &replication::COMPLETED, &replication::VERSION_PURGE_PENDING), target("", &replication::FAILED, &replication::VERSION_PURGE_FAILED), target("arn2", &replication::PENDING, &none)]);
    assert_eq!(mixed.replication_status_internal(), "arn1=COMPLETED;arn2=PENDING;");
    assert_eq!(mixed.version_purge_status_internal(), "arn1=PENDING;");
}

#[test]
fn the_purge_status_of_an_object_follows_the_same_rule() {
    let status = replication::StatusType::default();
    assert_eq!(infos(Vec::new()).version_purge_status(), replication::VersionPurgeStatusType(String::new()));
    let done = infos(vec![target("a", &status, &replication::VERSION_PURGE_COMPLETE)]);
    assert_eq!(done.version_purge_status(), *replication::VERSION_PURGE_COMPLETE);
    let waiting = infos(vec![target("a", &status, &replication::VERSION_PURGE_COMPLETE), target("b", &status, &replication::VERSION_PURGE_PENDING)]);
    assert_eq!(waiting.version_purge_status(), *replication::VERSION_PURGE_PENDING);
    let failed = infos(vec![target("a", &status, &replication::VERSION_PURGE_FAILED)]);
    assert_eq!(failed.version_purge_status(), *replication::VERSION_PURGE_FAILED);
}

#[test]
fn the_action_is_the_one_of_the_first_target_that_was_not_completed_before() {
    let none = VersionPurgeStatusType::default();
    let mut done_before = target("a", &replication::COMPLETED, &none);
    done_before.prev_replication_status = replication::COMPLETED.clone();
    done_before.replication_action = REPLICATE_METADATA;
    let mut now = target("b", &replication::COMPLETED, &none);
    now.replication_action = REPLICATE_ALL;
    let unnamed = ReplicatedTargetInfo { replication_action: REPLICATE_METADATA, ..Default::default() };
    assert_eq!(infos(vec![unnamed.clone(), done_before.clone(), now]).action().0, REPLICATE_ALL.0);
    assert_eq!(infos(vec![unnamed, done_before]).action().0, REPLICATE_NONE.0);
}

#[test]
fn a_resync_is_reported_when_a_named_target_was_resynced() {
    let none = VersionPurgeStatusType::default();
    let mut resynced = target("a", &replication::PENDING, &none);
    resynced.replication_resynced = true;
    let unnamed = ReplicatedTargetInfo { replication_resynced: true, ..Default::default() };
    assert!(infos(vec![resynced]).replication_resynced());
    assert!(!infos(vec![unnamed, target("b", &replication::PENDING, &none)]).replication_resynced());
}

#[test]
fn the_previous_state_of_a_target_seeds_its_next_replication() {
    let mut state = ReplicationState::default();
    state.targets.insert("arn1".to_string(), replication::FAILED.clone());
    state.purge_targets.insert("arn1".to_string(), replication::VERSION_PURGE_PENDING.clone());
    state.reset_statuses_map.insert("arn1".to_string(), "reset-id".to_string());
    let seeded = state.target_state("arn1");
    assert_eq!(seeded.prev_replication_status, *replication::FAILED);
    assert_eq!(seeded.version_purge_status, *replication::VERSION_PURGE_PENDING);
    assert_eq!(seeded.resync_timestamp, "reset-id");
    assert_eq!(state.target_state("other").prev_replication_status, replication::StatusType::default());
}

#[test]
fn the_state_of_an_object_is_rebuilt_from_what_the_targets_report() {
    let previous = ReplicationState { replicate_decision_str: "decision".to_string(), ..Default::default() };
    let mut resynced = target("arn1", &replication::COMPLETED, &replication::VERSION_PURGE_COMPLETE);
    resynced.resync_timestamp = "stamp".to_string();
    let state = get_replication_state(&infos(vec![resynced, target("arn2", &replication::PENDING, &VersionPurgeStatusType::default())]), &previous, "version");
    assert_eq!(state.replicate_decision_str, "decision");
    assert_eq!(state.replication_status_internal, "arn1=COMPLETED;arn2=PENDING;");
    assert_eq!(state.targets.get("arn2"), Some(&*replication::PENDING));
    assert_eq!(state.version_purge_status_internal, "arn1=COMPLETE;");
    assert_eq!(state.reset_statuses_map.get(&target_reset_header("arn1")).map(String::as_str), Some("stamp"));
    assert!(!state.reset_statuses_map.contains_key(&target_reset_header("arn2")));
}

#[test]
fn a_decision_string_is_parsed_into_the_decisions_per_target() {
    let ctx = Ctx::background();
    let (empty, error) = parse_replicate_decision(&ctx, "bkt", "");
    assert!(error.is_none() && empty.targets_map.is_empty());
    let (decision, error) = parse_replicate_decision(&ctx, "bkt", "arn1=\"true;false;arn1;id1\",,arn2=false;true;arn2;id2");
    assert!(error.is_none(), "{error:?}");
    let first = &decision.targets_map["arn1"];
    assert_eq!((first.replicate, first.synchronous, first.arn.as_str(), first.id.as_str()), (true, false, "arn1", "id1"));
    let second = &decision.targets_map["arn2"];
    assert_eq!((second.replicate, second.synchronous), (false, true));
    for malformed in ["arn1", "arn1=true;false;arn1", "a=b=c"] {
        let (_, error) = parse_replicate_decision(&ctx, "bkt", malformed);
        assert!(s3lite_errkit::has(&error.expect("an error"), &ReplicateDecisionError::InvalidFormat), "{malformed}");
    }
}

#[test]
fn the_size_of_an_object_is_read_from_the_content_range_header() {
    let range = |value: &str| {
        let mut headers = ::http::HeaderMap::new();
        headers.insert(::http::header::CONTENT_RANGE, value.parse().unwrap());
        headers
    };
    assert_eq!(parse_size_from_content_range(&range("bytes 0-9/1234")).unwrap(), 1234);
    assert_eq!(parse_size_from_content_range(&range("bytes 0-9/*")).unwrap(), -1, "a length that is not known yet");
    assert!(parse_size_from_content_range(&::http::HeaderMap::new()).unwrap_err().to_string().contains("not set"));
    assert!(parse_size_from_content_range(&range("items 1")).unwrap_err().to_string().contains("invalid Content-Range"));
    assert!(parse_size_from_content_range(&range("bytes 0-9/99999999999999999999999")).is_err());
}

#[test]
fn the_resync_status_has_a_name_and_the_bucket_status_starts_current() {
    for (status, name) in [(RESYNC_STARTED, "Ongoing"), (RESYNC_COMPLETED, "Completed"), (RESYNC_FAILED, "Failed"), (RESYNC_PENDING, "Pending"), (RESYNC_CANCELED, "Canceled"), (NO_RESYNC, "")] {
        assert_eq!(status.string(), name);
        assert_eq!(status.to_string(), name);
    }
    assert!(RESYNC_STARTED.is_valid() && !NO_RESYNC.is_valid());
    let mut fresh = new_bucket_resync_status("bkt");
    assert_eq!(fresh.version, RESYNC_META_VERSION);
    fresh.targets_map.insert("arn1".to_string(), TargetReplicationResyncStatus { resync_id: "id".to_string(), ..Default::default() });
    let copy = fresh.clone_tgt_stats();
    fresh.targets_map.clear();
    assert_eq!(copy["arn1"].resync_id, "id");
}

#[test]
fn the_options_of_a_difference_are_read_from_the_query() {
    let mut query = s3lite_urlkit::Values::default();
    assert!(!extract_replicate_diff_opts(&query).verbose);
    query.0.insert("verbose".to_string(), vec!["true".to_string()]);
    query.0.insert("arn".to_string(), vec!["arn:a".to_string()]);
    query.0.insert("prefix".to_string(), vec!["p/".to_string()]);
    let options = extract_replicate_diff_opts(&query);
    assert!(options.verbose);
    assert_eq!((options.arn.as_str(), options.prefix.as_str()), ("arn:a", "p/"));
}

#[test]
fn legacy_heal_metadata_qualifies_statuses_and_moves_the_reset_to_its_target() {
    use super::heal_candidate::HealCandidate;

    let app = Box::leak(Box::new(AppState::new()));
    let arn = "arn:s3lite:replication::11111111-1111-4111-8111-111111111111:archive";
    let legacy_reset = format!("{RESERVED_METADATA_PREFIX_LOWER}{REPLICATION_RESET}").to_ascii_uppercase();
    let mut original = ObjectInfo {
        replication_status: replication::FAILED.clone(),
        version_purge_status: replication::VERSION_PURGE_PENDING.clone(),
        ..Default::default()
    };
    original.user_defined.insert(legacy_reset.clone(), "2023-11-14T22:13:20Z;reset-a".into());
    original.user_defined.insert("x-amz-meta-note".into(), "unchanged".into());
    let configuration = ReplicationConfig {
        config: Some(replication::Config { role_arn: arn.into(), ..Default::default() }),
        ..Default::default()
    };
    let migrated = HealCandidate::new(app, original.clone(), &configuration);
    assert_eq!(migrated.object.replication_status_internal, format!("{arn}=FAILED;"));
    assert_eq!(migrated.object.version_purge_status_internal, format!("{arn}=PENDING;"));
    assert_eq!(migrated.user_defined[&target_reset_header(arn)], "2023-11-14T22:13:20Z;reset-a");
    assert_eq!(migrated.user_defined["x-amz-meta-note"], "unchanged");
    assert!(!migrated.user_defined.contains_key(&legacy_reset));
    assert!(original.user_defined.contains_key(&legacy_reset));

    let cfg_without_role = ReplicationConfig { config: Some(replication::Config::default()), ..Default::default() };
    let unaffected = HealCandidate::new(app, original, &cfg_without_role);
    assert!(unaffected.object.replication_status_internal.is_empty());
    assert!(unaffected.object.version_purge_status_internal.is_empty());
    assert!(unaffected.user_defined.contains_key(&legacy_reset));
    assert!(!unaffected.user_defined.contains_key(&target_reset_header(arn)));

    let empty = HealCandidate::new(app, ObjectInfo::default(), &configuration);
    assert!(empty.object.replication_status_internal.is_empty());
    assert!(empty.object.version_purge_status_internal.is_empty());
    assert!(empty.user_defined.is_empty());
}

#[tokio::test]
async fn heal_info_preserves_fixed_version_metadata_when_replication_cannot_be_scheduled() {
    use crate::internal::crypto::META_SEALED_KEY_SSEC;

    let app = Box::leak(Box::new(AppState::new()));
    let timestamp_key = format!("{RESERVED_METADATA_PREFIX_LOWER}{REPLICATION_TIMESTAMP}");
    let mut object = ObjectInfo {
        name: "daily/report.csv".into(),
        bucket: "archive".into(),
        version_id: "00000000-0000-0000-0000-000000000014".into(),
        e_tag: "object-etag".into(),
        size: 103,
        actual_size: Some(71),
        mod_time: Timestamp::from_secs_nanos(1_700_000_000, 8),
        user_tags: "kind=report".into(),
        replication_status: replication::PENDING.clone(),
        replication_status_internal: "one=PENDING;two=COMPLETED;".into(),
        checksum: vec![7, 11, 19],
        ..Default::default()
    };
    object.user_defined.insert(timestamp_key.clone(), "2023-11-14T22:15:00.000000003Z".into());
    object.user_defined.insert(target_reset_header("one"), "2023-11-14T22:13:20Z;reset-a".into());
    let configuration = ReplicationConfig::default();

    let clear = get_heal_replicate_object_info(app, object.clone(), &configuration).await;
    assert_eq!((clear.bucket.as_str(), clear.name.as_str()), ("archive", "daily/report.csv"));
    assert_eq!(clear.version_id, object.version_id);
    assert_eq!((clear.size, clear.actual_size), (103, 71));
    assert_eq!(clear.mod_time, object.mod_time);
    assert_eq!(clear.e_tag, object.e_tag);
    assert_eq!(clear.user_tags, object.user_tags);
    assert_eq!(clear.op_type, replication::HEAL_REPLICATION_TYPE);
    assert_eq!(clear.replication_timestamp, Timestamp::from_secs_nanos(1_700_000_100, 3));
    assert_eq!(clear.target_statuses["one"], *replication::PENDING);
    assert_eq!(clear.target_statuses["two"], *replication::COMPLETED);
    assert_eq!(clear.replication_state.reset_statuses_map["one"], "2023-11-14T22:13:20Z;reset-a");
    assert!(clear.target_purge_statuses.is_empty());
    assert!(!clear.delete_marker && !clear.ssec && clear.checksum.is_empty());
    assert!(!clear.dsc.replicate_any() && clear.existing_obj_resync.empty());

    object.user_defined.remove(&timestamp_key);
    object.user_defined.insert(META_SEALED_KEY_SSEC.into(), "stored-metadata-value".into());
    let encrypted = get_heal_replicate_object_info(app, object, &configuration).await;
    assert!(encrypted.ssec);
    assert_eq!(encrypted.checksum, [7, 11, 19]);
    assert_eq!(encrypted.replication_timestamp, Timestamp::from_secs_nanos(0, 0));
    assert_eq!(encrypted.actual_size, 71);
}

#[tokio::test]
async fn a_marker_resync_uses_current_rules_and_only_admits_matching_configured_targets() {
    use crate::bucket_replication::{ReplicationConfigResync, object_needs_resync_for_arn};
    use crate::admin_types::{BucketTarget, BucketTargets};
    use std::collections::HashMap;

    const PRIMARY: &str = "arn:s3lite:replication::11111111-1111-4111-8111-111111111111:archive-a";
    const NO_MARKERS: &str = "arn:s3lite:replication::22222222-2222-4222-8222-222222222222:archive-b";
    const NO_RULE: &str = "arn:s3lite:replication::33333333-3333-4333-8333-333333333333:archive-c";
    let xml = format!(r#"<ReplicationConfiguration>
        <Rule><ID>primary</ID><Priority>2</Priority><Status>Enabled</Status><Filter><Prefix>daily/</Prefix></Filter>
          <ExistingObjectReplication><Status>Enabled</Status></ExistingObjectReplication>
          <DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication>
          <Destination><Bucket>{PRIMARY}</Bucket></Destination>
        </Rule>
        <Rule><ID>other</ID><Priority>1</Priority><Status>Enabled</Status><Filter><Prefix>daily/</Prefix></Filter>
          <ExistingObjectReplication><Status>Enabled</Status></ExistingObjectReplication>
          <DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication>
          <Destination><Bucket>{NO_MARKERS}</Bucket></Destination>
        </Rule>
    </ReplicationConfiguration>"#);
    let cutoff = Timestamp::from_secs_nanos(200, 0);
    let remotes = BucketTargets {
        targets: [PRIMARY, NO_MARKERS, NO_RULE].into_iter().map(|arn| BucketTarget {
            arn: arn.into(),
            reset_id: "reset-june".into(),
            reset_before_date: cutoff,
            ..Default::default()
        }).collect(),
    };
    let configuration = ReplicationConfig {
        config: Some(replication::parse_config(&mut xml.as_bytes()).unwrap()),
        remotes: Some(remotes),
    };
    let mut recorded = ReplicateDecision::default();
    recorded.set(new_replicate_target_decision(PRIMARY, false, false));
    let statuses = HashMap::from([(PRIMARY.into(), replication::COMPLETED.clone())]);
    let app = Box::leak(Box::new(AppState::new()));
    let mut marker = ObjectInfo {
        bucket: "archive".into(),
        name: "daily/report.csv".into(),
        version_id: "00000000-0000-0000-0000-000000000001".into(),
        delete_marker: true,
        mod_time: Timestamp::from_secs_nanos(199, 0),
        ..Default::default()
    };
    let decision = configuration.resync_with_state(app, &marker, &recorded, &statuses).await;
    let targets = decision.targets.as_ref().unwrap();
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[PRIMARY].reset_id, "reset-june");
    assert_eq!(targets[PRIMARY].reset_before_date, cutoff);
    let info = ReplicateObjectInfo { existing_obj_resync: decision, ..Default::default() };
    assert!(object_needs_resync_for_arn(&info, PRIMARY));
    assert!(!object_needs_resync_for_arn(&info, NO_MARKERS));
    assert!(!object_needs_resync_for_arn(&info, NO_RULE));

    marker.mod_time = cutoff;
    let decision = configuration.resync_with_state(app, &marker, &recorded, &statuses).await;
    assert!(!decision.must_resync_target(PRIMARY), "the cutoff itself is outside the reset");
    marker.name = "weekly/report.csv".into();
    assert!(configuration.resync_with_state(app, &marker, &recorded, &statuses).await.empty());

    marker.delete_marker = false;
    let not_scheduled = configuration.resync_with_state(app, &marker, &recorded, &statuses).await;
    assert!(not_scheduled.targets.unwrap().is_empty());
}

#[tokio::test]
async fn a_configuration_that_never_resolved_its_targets_admits_no_resync_target() {
    use crate::bucket_replication::ReplicationConfigResync;
    use std::collections::HashMap;

    const PRIMARY: &str = "arn:s3lite:replication::11111111-1111-4111-8111-111111111111:archive-a";
    let xml = format!(r#"<ReplicationConfiguration>
        <Rule><ID>primary</ID><Priority>2</Priority><Status>Enabled</Status><Filter><Prefix>daily/</Prefix></Filter>
          <ExistingObjectReplication><Status>Enabled</Status></ExistingObjectReplication>
          <DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication>
          <Destination><Bucket>{PRIMARY}</Bucket></Destination>
        </Rule>
    </ReplicationConfiguration>"#);
    let app = Box::leak(Box::new(AppState::new()));
    let configuration = ReplicationConfig {
        config: Some(replication::parse_config(&mut xml.as_bytes()).unwrap()),
        remotes: None,
    };
    let mut recorded = ReplicateDecision::default();
    recorded.set(new_replicate_target_decision(PRIMARY, true, false));
    let marker = ObjectInfo {
        bucket: "archive".into(),
        name: "daily/report.csv".into(),
        version_id: "00000000-0000-0000-0000-000000000001".into(),
        delete_marker: true,
        mod_time: Timestamp::from_secs_nanos(199, 0),
        ..Default::default()
    };
    let statuses = HashMap::new();

    let decision = configuration.resync_with_state(app, &marker, &recorded, &statuses).await;
    assert_eq!(decision.targets.as_ref().unwrap().len(), 0,
        "a rule that matches the marker admits no target while the configuration has none");
    assert!(!decision.must_resync() && !decision.must_resync_target(PRIMARY));
    assert!(!decision.empty(), "the question was answered, the answer simply names no target");

    let without_state = configuration.resync(&marker, &recorded, &statuses);
    assert_eq!(without_state.targets.as_ref().unwrap().len(), 0,
        "the same decision is taken without the application state");
}

#[test]
fn pending_lifecycle_expiry_projects_marker_replication_and_version_purge_separately() {
    use crate::bucket_replication::ilm_expiry_replication_task;

    let stamp = Timestamp::from_secs_nanos(777, 9);
    let version = "00000000-0000-0000-0000-000000000007";
    let mut result = ObjectInfo {
        bucket: "result-bucket".into(),
        name: "result-key".into(),
        delete_marker: true,
        version_id: version.into(),
        mod_time: stamp,
        ..Default::default()
    };
    assert!(ilm_expiry_replication_task("archive", "reports/daily", &result).is_none());

    result.replication_status = replication::PENDING.clone();
    result.replication_status_internal = "target=PENDING;".into();
    let created = ilm_expiry_replication_task("archive", "reports/daily", &result).unwrap();
    assert_eq!((created.bucket.as_str(), created.deleted_object.object_name.as_str()), ("archive", "reports/daily"));
    assert_eq!(created.event_type, "replicate:ilm:delete");
    assert!(created.deleted_object.delete_marker);
    assert!(created.deleted_object.version_id.is_empty());
    assert_eq!(created.deleted_object.delete_marker_version_id, version);
    assert_eq!(created.deleted_object.delete_marker_m_time.time, Some(stamp));
    assert_eq!(created.deleted_object.replication_state.targets["target"], *replication::PENDING);
    assert!(!created.is_version_purge());

    result.replication_status = replication::COMPLETED.clone();
    result.version_purge_status = replication::VERSION_PURGE_PENDING.clone();
    result.version_purge_status_internal = "target=PENDING;".into();
    let purge = ilm_expiry_replication_task("archive", "reports/daily", &result).unwrap();
    assert_eq!(purge.deleted_object.version_id, version);
    assert!(purge.deleted_object.delete_marker_version_id.is_empty());
    assert!(purge.deleted_object.delete_marker && purge.is_version_purge());
    assert_eq!(purge.deleted_object.replication_state.purge_targets["target"], *replication::VERSION_PURGE_PENDING);

    result.delete_marker = false;
    let removed = ilm_expiry_replication_task("archive", "reports/daily", &result).unwrap();
    assert!(!removed.deleted_object.delete_marker);
    assert_eq!(removed.deleted_object.version_id, version);
    assert!(removed.is_version_purge());
}
