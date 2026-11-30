use super::*;
use s3lite_types::reloc::replication::target_reset_header;

const ARN: &str = "arn:minio:replication::id:dst";
const RESET_CUTOFF_SECONDS: i64 = 1_700_000_000;

fn object_with(reset: Option<&str>, age_secs: i64) -> ObjectInfo {
    let mut info = ObjectInfo { mod_time: Timestamp::from_secs_nanos(RESET_CUTOFF_SECONDS - age_secs, 0), ..Default::default() };
    if let Some(reset) = reset {
        info.user_defined.insert(target_reset_header(ARN), reset.to_string());
    }
    info
}

fn next_day_cutoff() -> Timestamp {
    Timestamp::from_secs_nanos(RESET_CUTOFF_SECONDS + 86_400, 0)
}

#[test]
fn an_object_is_resynced_when_it_was_never_replicated_or_a_newer_reset_asks_for_it() {
    let empty = replication::StatusType(String::new());
    // never replicated: a reset that reaches back to it, otherwise the missing status decides
    assert!(resync_target(&object_with(None, 10), ARN, "reset-1", next_day_cutoff(), &replication::COMPLETED).replicate);
    assert!(resync_target(&object_with(None, 10), ARN, "", next_day_cutoff(), &empty).replicate);
    assert!(!resync_target(&object_with(None, 10), ARN, "", next_day_cutoff(), &replication::COMPLETED).replicate);
    // replicated before: no reset in progress, a malformed mark, the same reset done, a new reset
    assert!(!resync_target(&object_with(Some("2024;reset-0"), 10), ARN, "", next_day_cutoff(), &empty).replicate);
    assert!(!resync_target(&object_with(Some("2024;reset-0"), 10), ARN, "reset-1", *TIME_SENTINEL, &empty).replicate);
    assert!(!resync_target(&object_with(Some("no-separator"), 10), ARN, "reset-1", next_day_cutoff(), &empty).replicate);
    assert!(!resync_target(&object_with(Some("2024;reset-1"), 10), ARN, "reset-1", next_day_cutoff(), &replication::COMPLETED).replicate);
    assert!(!resync_target(&object_with(Some("2024;reset-1"), 10), ARN, "reset-1", next_day_cutoff(), &replication::FAILED).replicate);
    assert!(resync_target(&object_with(Some("2024;reset-0"), 10), ARN, "reset-1", next_day_cutoff(), &replication::COMPLETED).replicate);
    // the mark of the older servers is read too
    let mut old = object_with(None, 10);
    old.user_defined.insert(xhttp::SRV_REPLICATION_RESET_STATUS.to_string(), "2024;reset-0".to_string());
    assert!(resync_target(&old, ARN, "reset-1", next_day_cutoff(), &replication::COMPLETED).replicate);
}

#[test]
fn the_end_status_of_a_resync_follows_the_cause_it_was_interrupted_by() {
    let canceled = anyhow::Error::new(ErrResyncCanceled);
    let other = anyhow!("shutdown");
    assert_eq!(final_resync_status(RESYNC_COMPLETED, Some(&canceled)), RESYNC_CANCELED);
    assert_eq!(final_resync_status(RESYNC_COMPLETED, Some(&other)), RESYNC_FAILED);
    assert_eq!(final_resync_status(RESYNC_COMPLETED, None), RESYNC_COMPLETED);
    assert_eq!(final_resync_status(RESYNC_STARTED, Some(&other)), RESYNC_STARTED);
}

fn target(status: replication::StatusType, purge: replication::VersionPurgeStatusType, error: Option<Error>, size: i64) -> ReplicatedTargetInfo {
    ReplicatedTargetInfo { arn: ARN.to_string(), replication_status: status, version_purge_status: purge, err: error.map(std::sync::Arc::new), size, ..Default::default() }
}

#[test]
fn a_target_counts_as_replicated_only_when_it_says_so_and_a_missing_target_is_a_failure() {
    let plain = ReplicateObjectInfo { name: "o".to_string(), bucket: "b".to_string(), size: 50, ..Default::default() };
    let done = target(replication::COMPLETED.clone(), Default::default(), None, 0);
    assert!(resync_target_succeeded(&done, &plain));
    assert!(!resync_target_succeeded(&target(replication::FAILED.clone(), Default::default(), None, 0), &plain));
    assert!(!resync_target_succeeded(&target(replication::COMPLETED.clone(), Default::default(), Some(anyhow!("refused")), 0), &plain));
    let purge = ReplicateObjectInfo { version_purge_status: replication::VERSION_PURGE_PENDING.clone(), ..plain.clone() };
    assert!(resync_target_succeeded(&target(Default::default(), replication::VERSION_PURGE_COMPLETE.clone(), None, 0), &purge));
    assert!(!resync_target_succeeded(&done, &purge));

    let rinfos = |targets: Vec<ReplicatedTargetInfo>| ReplicatedInfos { targets, ..Default::default() };
    let ok = resync_result_for(&rinfos(vec![done.clone()]), ARN, &plain);
    assert_eq!((ok.replicated_count, ok.replicated_size, ok.failed_count), (1, 50, 0), "a target that reports no size is counted with the size of the object");
    let sized = resync_result_for(&rinfos(vec![target(replication::COMPLETED.clone(), Default::default(), None, 7)]), ARN, &plain);
    assert_eq!(sized.replicated_size, 7);
    let failed = resync_result_for(&rinfos(vec![target(replication::FAILED.clone(), Default::default(), None, 0)]), ARN, &plain);
    assert_eq!((failed.failed_count, failed.failed_size), (1, 50));
    let other_target = ReplicatedTargetInfo { arn: "arn:other".to_string(), ..done };
    let absent = resync_result_for(&rinfos(vec![other_target]), ARN, &plain);
    assert_eq!((absent.failed_count, absent.failed_size, absent.object.as_str()), (1, 50, "o"));
}

#[test]
fn a_reset_is_exclusive_at_its_cutoff_and_prefers_the_named_targets_marker() {
    let cutoff = Timestamp::from_secs_nanos(RESET_CUTOFF_SECONDS, 0);
    for age in [1, 0, -1] {
        for marker in [None, Some("2024;old-reset")] {
            let object = object_with(marker, age);
            let decision = resync_target(&object, ARN, "new-reset", cutoff, &replication::COMPLETED);
            assert_eq!(decision.replicate, age > 0, "marker {marker:?}, age {age}");
            assert_eq!(decision.reset_id, "new-reset");
            assert_eq!(decision.reset_before_date, cutoff);
        }
    }

    let mut object = object_with(Some("2024;new-reset"), 1);
    object.user_defined.insert(xhttp::SRV_REPLICATION_RESET_STATUS.to_string(), "2024;old-reset".to_string());
    assert!(!resync_target(&object, ARN, "new-reset", cutoff, &replication::COMPLETED).replicate);
    object.user_defined.remove(&target_reset_header(ARN));
    assert!(resync_target(&object, ARN, "new-reset", cutoff, &replication::COMPLETED).replicate);
}

#[test]
fn only_a_completed_replica_with_the_duplicate_response_counts_as_success() {
    let object = ReplicateObjectInfo { size: 60, ..Default::default() };
    for (status, code, expected) in [
        (replication::COMPLETED.clone(), "PreconditionFailed", true),
        (replication::FAILED.clone(), "PreconditionFailed", false),
        (replication::COMPLETED.clone(), "InvalidRequest", false),
    ] {
        let response = s3c::ErrorResponse { code: code.to_string(), ..Default::default() };
        let reported = target(status, Default::default(), Some(anyhow::Error::new(response)), 17);
        let info = ReplicatedInfos { targets: vec![reported], ..Default::default() };
        let result = resync_result_for(&info, ARN, &object);
        let counts = (result.replicated_count, result.replicated_size, result.failed_count, result.failed_size);
        assert_eq!(counts, if expected { (1, 17, 0, 0) } else { (0, 0, 1, 60) }, "{code}");
    }
}

#[test]
fn replication_work_keeps_per_target_metadata_and_only_carries_customer_encrypted_checksums() {
    let modification = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let stamp = format!("{RESERVED_METADATA_PREFIX_LOWER}{REPLICATION_TIMESTAMP}");
    let mut object = ObjectInfo {
        bucket: "reports".to_string(),
        name: "november.csv".to_string(),
        version_id: "00000000-0000-4000-8000-000000000001".to_string(),
        e_tag: "etag".to_string(),
        size: 128,
        actual_size: Some(100),
        mod_time: modification,
        user_tags: "class=report".to_string(),
        replication_status_internal: format!("{ARN}=COMPLETED;"),
        version_purge_status_internal: format!("{ARN}=PENDING;"),
        user_defined: std::collections::HashMap::from([(stamp.clone(), "2024-01-02T03:04:05Z".to_string())]),
        checksum: vec![3, 1, 4],
        ..Default::default()
    };
    let mut decision = ReplicateDecision::default();
    decision.set(s3lite_types::reloc::replication::new_replicate_target_decision(ARN, true, false));
    let task = replicate_object_info_of(&object, decision.clone(), replication::OBJECT_REPLICATION_TYPE);
    assert_eq!(task.bucket, object.bucket);
    assert_eq!(task.name, object.name);
    assert_eq!(task.version_id, object.version_id);
    assert_eq!(task.e_tag, object.e_tag);
    assert_eq!((task.size, task.actual_size, task.mod_time), (128, 100, modification));
    assert_eq!(task.user_tags, "class=report");
    assert_eq!(task.op_type, replication::OBJECT_REPLICATION_TYPE);
    assert!(task.dsc.targets_map[ARN].replicate);
    assert_eq!(task.replication_state.replicate_decision_str, format!("{ARN}=true;false;{ARN};"));
    assert_eq!(task.target_statuses[ARN], *replication::COMPLETED);
    assert_eq!(task.target_purge_statuses[ARN], *replication::VERSION_PURGE_PENDING);
    assert_eq!(task.replication_timestamp.to_rfc3339_nano(), "2024-01-02T03:04:05Z");
    assert!(!task.ssec);
    assert!(task.checksum.is_empty());

    object.user_defined.insert(crypto::META_SEALED_KEY_SSEC.to_string(), "fixture".to_string());
    object.user_defined.insert(stamp, "no timestamp".to_string());
    let task = replicate_object_info_of(&object, decision, replication::METADATA_REPLICATION_TYPE);
    assert_eq!(task.op_type, replication::METADATA_REPLICATION_TYPE);
    assert!(task.ssec);
    assert_eq!(task.checksum, object.checksum);
    assert!(task.replication_timestamp.is_zero());
}

#[test]
fn the_resyncer_starts_with_every_worker_slot_available() {
    let app = Box::leak(Box::new(AppState::new()));
    let state = newresyncer(app);
    assert!(state.status_map.lock().is_empty());
    assert!(state.cancel_resyncs.lock().is_empty());
    assert_eq!(state.worker_size, RESYNC_WORKER_CNT);
    assert_eq!(state.worker_ch.capacity(), 0);
    let mut available = state.worker_ch_rx.try_lock().unwrap();
    for _ in 0..state.worker_size {
        available.try_recv().unwrap();
    }
    assert!(matches!(available.try_recv(), Err(tokio::sync::mpsc::error::TryRecvError::Empty)));
    assert_eq!(state.worker_ch.capacity(), RESYNC_WORKER_CNT);
}

#[tokio::test]
async fn finishing_resync_applies_queued_worker_outcomes_before_returning() {
    let applied = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let observe = applied.clone();
    let mut results = start_resync_results(Arc::new(move |result| {
        let observe = observe.clone();
        Box::pin(async move {
            observe.lock().push((result.object, result.replicated_count, result.failed_count));
        })
    }));
    let (input, mut work) = tokio::sync::mpsc::channel::<ReplicateObjectInfo>(2);
    for name in ["first", "second"] {
        input.try_send(ReplicateObjectInfo { name: name.to_string(), ..Default::default() }).unwrap_or_else(|_| panic!("worker input has room"));
    }
    let output = results.ch.as_ref().unwrap().clone();
    let worker = tokio::spawn(async move {
        while let Some(item) = work.recv().await {
            let success = item.name == "first";
            output.send(TargetReplicationResyncStatus {
                object: item.name,
                replicated_count: if success { 1 } else { 0 },
                failed_count: if success { 0 } else { 1 },
                ..Default::default()
            }).await.unwrap();
        }
    });
    let mut workers = vec![Some(input)];
    let mut handles = vec![worker];
    results.finish(&mut workers, &mut handles).await;

    assert_eq!(applied.lock().as_slice(), &[("first".to_string(), 1, 0), ("second".to_string(), 0, 1)]);
    assert!(workers[0].is_none() && handles.is_empty());
    assert!(results.ch.is_none() && results.wg.is_none());
}
