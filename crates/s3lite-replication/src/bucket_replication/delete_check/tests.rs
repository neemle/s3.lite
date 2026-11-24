use super::*;
use crate::internal::bucket::replication;

const ARN: &str = "arn:minio:replication::target:dst";

fn decision(version: &ObjectInfo, replicate: bool) -> Option<bool> {
    let (request, options) = (ObjectToDelete::default(), ObjectOptions::default());
    DeleteCheck { bucket: "bucket", request: &request, version, options: &options, lookup_error: None }.known_version_decision(ARN, replicate).map(|decision| decision.replicate)
}

#[test]
fn a_marker_the_lookup_found_is_decided_by_what_the_target_tracks_or_by_the_rule() {
    let marker = |status: &str| ObjectInfo { delete_marker: true, replication_status_internal: format!("{ARN}={status};"), ..Default::default() };
    assert_eq!(decision(&marker("PENDING"), false), Some(false), "tracked as pending: decided, the rule says no");
    assert_eq!(decision(&marker("COMPLETED"), true), Some(true));
    assert_eq!(decision(&marker("FAILED"), false), Some(false));
    assert_eq!(decision(&marker("REPLICA"), true), Some(true), "not tracked but the rule selects it");
    assert_eq!(decision(&marker("REPLICA"), false), None, "not tracked and not selected: the purge status decides, and it is empty");
}

#[test]
fn a_version_with_a_purge_that_was_not_finished_is_replicated_again() {
    let version = |status: replication::VersionPurgeStatusType| ObjectInfo { version_purge_status: status, ..Default::default() };
    assert_eq!(decision(&version(replication::VERSION_PURGE_PENDING.clone()), false), Some(true));
    assert_eq!(decision(&version(replication::VERSION_PURGE_FAILED.clone()), false), Some(true));
    assert_eq!(decision(&version(replication::VERSION_PURGE_COMPLETE.clone()), true), Some(false));
    assert_eq!(decision(&ObjectInfo::default(), true), None, "a version without a purge and no marker is not decided");
}
