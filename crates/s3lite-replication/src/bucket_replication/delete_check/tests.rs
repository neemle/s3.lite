use super::*;
use crate::internal::bucket::replication;

const ARN: &str = "arn:s3lite:replication::target:dst";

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

use crate::bucket_replication::object_doubles_tests::with_replication_state;
use std::collections::HashMap;

#[test]
fn the_options_of_a_delete_name_the_version_the_request_targets_and_say_whether_a_customer_key_is_on_it() {
    let request = ObjectToDelete { object_v: ObjectV { object_name: "year/report.csv".into(), version_id: "v-requested".into(), ..Default::default() }, ..Default::default() };
    let version = ObjectInfo {
        user_defined: HashMap::from([(crypto::META_SEALED_KEY_SSEC.to_string(), "sealed".to_string())]),
        user_tags: "team=ops".to_string(),
        delete_marker: true,
        ..Default::default()
    };
    let check = DeleteCheck { bucket: "bucket", request: &request, version: &version, options: &ObjectOptions::default(), lookup_error: None };

    let options = check.object_options();
    assert_eq!(options.name, "year/report.csv");
    assert_eq!(options.version_id, "v-requested", "the version the request names, not the one the lookup found");
    assert!(options.ssec, "a customer key at the source limits what the delete may carry");
    assert_eq!(options.user_tags, "team=ops", "the tags of the version select the rules");
    assert!(options.delete_marker);
    assert_eq!(options.op_type, replication::DELETE_REPLICATION_TYPE);
}

#[tokio::test]
async fn a_delete_is_replicated_to_a_known_target_only_if_the_rule_selects_it_and_only_a_sync_target_makes_it_synchronous() {
    let app = Box::leak(Box::new(AppState::new()));
    let targets = with_replication_state(app);
    targets.update_all_targets("bucket", Some(&admin_types::BucketTargets {
        targets: vec![admin_types::BucketTarget { arn: ARN.into(), endpoint: "replica.example.test".into(), target_bucket: "replica".into(), replication_sync: true, ..Default::default() }],
    }));

    let (request, options, version) = (ObjectToDelete::default(), ObjectOptions::default(), ObjectInfo::default());
    let check = DeleteCheck { bucket: "bucket", request: &request, version: &version, options: &options, lookup_error: None };

    let decision = check.live_decision(app, ARN, true);
    assert_eq!(decision.arn, ARN);
    assert!(decision.replicate, "the rule selects the delete");
    assert!(decision.synchronous, "the target was registered as a synchronous one");

    let unknown = check.live_decision(app, "arn:s3lite:replication::nowhere:dst", true);
    assert!(!unknown.replicate && !unknown.synchronous, "a target this cluster has no client for is not replicated at all");

    let not_selected = check.live_decision(app, ARN, false);
    assert!(!not_selected.replicate, "the rule did not select the delete");
    assert!(not_selected.synchronous, "the target is still the synchronous one it is");
}
