use super::*;
use s3lite_types::reloc::replication::target_reset_header;

const ARN: &str = "arn:minio:replication::id:dst";

fn object_with(reset: Option<&str>, age_secs: i64) -> ObjectInfo {
    let mut info = ObjectInfo { mod_time: Timestamp(chrono::Utc::now() - chrono::Duration::seconds(age_secs)), ..Default::default() };
    if let Some(reset) = reset {
        info.user_defined.insert(target_reset_header(ARN), reset.to_string());
    }
    info
}

fn tomorrow() -> Timestamp {
    Timestamp(chrono::Utc::now() + chrono::Duration::days(1))
}

#[test]
fn an_object_is_resynced_when_it_was_never_replicated_or_a_newer_reset_asks_for_it() {
    let empty = replication::StatusType(String::new());
    // never replicated: a reset that reaches back to it, otherwise the missing status decides
    assert!(resync_target(&object_with(None, 10), ARN, "reset-1", tomorrow(), &replication::COMPLETED).replicate);
    assert!(resync_target(&object_with(None, 10), ARN, "", tomorrow(), &empty).replicate);
    assert!(!resync_target(&object_with(None, 10), ARN, "", tomorrow(), &replication::COMPLETED).replicate);
    // replicated before: no reset in progress, a malformed mark, the same reset done, a new reset
    assert!(!resync_target(&object_with(Some("2024;reset-0"), 10), ARN, "", tomorrow(), &empty).replicate);
    assert!(!resync_target(&object_with(Some("2024;reset-0"), 10), ARN, "reset-1", *TIME_SENTINEL, &empty).replicate);
    assert!(!resync_target(&object_with(Some("no-separator"), 10), ARN, "reset-1", tomorrow(), &empty).replicate);
    assert!(!resync_target(&object_with(Some("2024;reset-1"), 10), ARN, "reset-1", tomorrow(), &replication::COMPLETED).replicate);
    assert!(!resync_target(&object_with(Some("2024;reset-1"), 10), ARN, "reset-1", tomorrow(), &replication::FAILED).replicate);
    assert!(resync_target(&object_with(Some("2024;reset-0"), 10), ARN, "reset-1", tomorrow(), &replication::COMPLETED).replicate);
    // the mark of the older servers is read too
    let mut old = object_with(None, 10);
    old.user_defined.insert(xhttp::SRV_REPLICATION_RESET_STATUS.to_string(), "2024;reset-0".to_string());
    assert!(resync_target(&old, ARN, "reset-1", tomorrow(), &replication::COMPLETED).replicate);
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
