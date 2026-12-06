use super::{DeleteAllMatch, NO_OP, ObjectOptions, PURGE, SRBucketDeleteOp, TransitionOptions, eval_metadata_fn_sync};
use crate::internal::bucket::replication;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{FileInfo, ObjectInfo};
use s3lite_types::reloc::replication::{REPLICATION_STATUS, ReplicateDecision, ReplicateTargetDecision};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use std::sync::Arc;

const VERSION: &str = "45b474bc-d27b-4877-bab6-cd03ab20318c";
const TARGET: &str = "arn:s3lite:replication:region:8ebdd365-e318-45ff-bcf9-2ce2debf9ecc:copies";

fn decision() -> ReplicateDecision {
    let mut decision = ReplicateDecision::default();
    decision.set(ReplicateTargetDecision { replicate: true, arn: TARGET.into(), ..Default::default() });
    decision
}

#[test]
fn replication_metadata_distinguishes_delete_markers_permanent_deletes_and_uploads() {
    let mut options = ObjectOptions::default();
    options.set_delete_replication_state(decision(), "");
    assert_eq!(options.delete_marker_replication_status(), *replication::PENDING);
    assert!(options.version_purge_status().empty());
    options.version_id = VERSION.into();
    options.set_delete_replication_state(decision(), VERSION);
    assert_eq!(options.version_purge_status(), *replication::VERSION_PURGE_PENDING);
    assert!(options.delete_marker_replication_status().empty());
    options.set_replica_status(replication::REPLICA.clone());
    assert_eq!(options.delete_marker_replication_status(), *replication::REPLICA);
    assert!(!options.delete_replication.replica_time_stamp.is_zero());

    assert!(options.put_replication_state().targets.is_empty());
    let name = format!("{RESERVED_METADATA_PREFIX_LOWER}{REPLICATION_STATUS}");
    options.user_defined.insert(name, decision().pending_status());
    let upload = options.put_replication_state();
    assert_eq!(upload.targets[TARGET], *replication::PENDING);
}

#[test]
fn ordinary_and_replica_version_purges_follow_the_replication_state() {
    let mut options = ObjectOptions { version_id: VERSION.into(), ..Default::default() };
    assert!(options.is_version_purge());
    options.set_delete_replication_state(decision(), VERSION);
    assert!(!options.is_version_purge());
    options.delete_replication.version_purge_status_internal = replication::VERSION_PURGE_COMPLETE.to_string();
    assert!(options.is_version_purge());
    options.delete_replication.version_purge_status_internal = "pending write from older node".into();
    options.delete_replication.purge_targets.clear();
    assert!(!options.is_version_purge());
    options.delete_replication = Default::default();
    options.delete_replication.replication_status_internal = decision().pending_status();
    assert!(!options.is_version_purge());
    options.delete_replication.replication_status_internal = replication::PENDING.string();
    assert!(!options.is_version_purge());
    options.delete_replication = Default::default();
    options.set_replica_status(replication::REPLICA.clone());
    assert!(!options.is_version_purge());
    options.replication_request = true;
    assert!(options.is_version_purge());
}

#[test]
fn a_permanent_single_version_purge_excludes_markers_expiry_and_data_moves() {
    for id in ["", "null", "unparseable", "00000000-0000-0000-0000-000000000000"] {
        assert!(!ObjectOptions { version_id: id.into(), ..Default::default() }.is_version_purge());
    }
    let version = || ObjectOptions { version_id: VERSION.into(), ..Default::default() };
    let other_operations = [
        ObjectOptions { delete_marker: true, ..version() },
        ObjectOptions { delete_prefix: true, ..version() },
        ObjectOptions { data_movement: true, ..version() },
        ObjectOptions { incl_free_versions: true, ..version() },
        ObjectOptions { expiration: super::ExpirationOptions { expire: true, ..Default::default() }, ..version() },
        ObjectOptions { transition: TransitionOptions { tier: "archive".into(), ..Default::default() }, ..version() },
    ];
    assert!(other_operations.iter().all(|options| !options.is_version_purge()));
}

fn expect_delete_rejection(options: ObjectOptions, reason: &str) {
    let error = options.delete_all_invalid().unwrap_err();
    assert!(error.to_string().contains(reason), "{error}");
}

#[test]
fn a_purge_of_every_version_rejects_other_delete_operations() {
    let purge = || ObjectOptions { delete_all_versions: true, ..Default::default() };
    expect_delete_rejection(ObjectOptions::default(), "only a purge");
    expect_delete_rejection(ObjectOptions { delete_prefix: true, ..purge() }, "prefix delete");
    expect_delete_rejection(ObjectOptions { delete_prefix_object: true, ..purge() }, "prefix delete");
    expect_delete_rejection(ObjectOptions { version_id: VERSION.into(), ..purge() }, "single version");
    expect_delete_rejection(ObjectOptions { data_movement: true, ..purge() }, "moves no data");
    expect_delete_rejection(ObjectOptions { delete_marker: true, ..purge() }, "creates no delete marker");
    expect_delete_rejection(ObjectOptions { versioned: true, ..purge() }, "creates no delete marker");
    expect_delete_rejection(ObjectOptions { version_suspended: true, ..purge() }, "creates no delete marker");
    expect_delete_rejection(ObjectOptions { replication_request: true, ..purge() }, "options of other deletes");
}

#[test]
fn an_expiry_or_an_authorized_batch_can_approve_a_purge_of_all_versions() {
    let mut opts = ObjectOptions { delete_all_versions: true, ..Default::default() };
    expect_delete_rejection(opts.clone(), "exactly one approval");
    opts.expiration.expire = true;
    opts.delete_all_invalid().unwrap();

    let latest = Arc::new(DeleteAllMatch { version_id: VERSION.into(), ..Default::default() });
    opts.delete_all_latest = Some(latest);
    expect_delete_rejection(opts.clone(), "exactly one approval");
    opts.expiration.expire = false;
    expect_delete_rejection(opts.clone(), "authorizes the versions");
    opts.delete_all_authorize = Some(Arc::new(|_| Box::pin(async { Ok(()) })));
    opts.delete_all_invalid().unwrap();
    opts.incl_free_versions = true;
    expect_delete_rejection(opts, "options of other deletes");
}

#[test]
fn a_purge_rejects_options_that_belong_to_transition_or_single_object_metadata_checks() {
    let purge = || ObjectOptions { delete_all_versions: true, ..Default::default() };
    let reason = "options of other deletes";
    let transition = TransitionOptions { tier: "archive".into(), ..Default::default() };
    expect_delete_rejection(ObjectOptions { transition, ..purge() }, reason);
    let check = Arc::new(|_: ObjectInfo| Box::pin(async { true }) as futures::future::BoxFuture<'static, bool>);
    expect_delete_rejection(ObjectOptions { check_precond_fn: Some(check), ..purge() }, reason);
    let evaluate = eval_metadata_fn_sync(|_, error| (ReplicateDecision::default(), error));
    expect_delete_rejection(ObjectOptions { eval_metadata_fn: Some(evaluate), ..purge() }, reason);
    let bypass: super::EvalRetentionBypassFn = Arc::new(|_, error| Box::pin(async move { error.map_or(Ok(()), Err) }));
    expect_delete_rejection(ObjectOptions { eval_retention_bypass_fn: Some(bypass), ..purge() }, reason);
    let expiration = super::ExpirationOptions { checked_all_pools: true, ..Default::default() };
    expect_delete_rejection(ObjectOptions { expiration, ..purge() }, reason);
}

#[test]
fn a_transition_with_restore_or_version_metadata_is_distinct_from_default() {
    use s3lite_types::cmd::restore_attempt::RestoreAttempt;
    use s3lite_types::reloc::ilm::RestoreObjectRequest;

    let request = Arc::new(RestoreObjectRequest { days: 2, ..Default::default() });
    let attempt = Arc::new(RestoreAttempt { id: "restore-1".into(), version_id: VERSION.into(), ..Default::default() });
    let active = [
        TransitionOptions { status: "pending".into(), ..Default::default() },
        TransitionOptions { e_tag: "restore-etag".into(), ..Default::default() },
        TransitionOptions { restore_request: Some(request), ..Default::default() },
        TransitionOptions { restore_expiry: Timestamp::from_unix(1_760_000_000, 0).unwrap(), ..Default::default() },
        TransitionOptions { expire_restored: true, ..Default::default() },
        TransitionOptions { attempt: Some(attempt), ..Default::default() },
    ];
    assert!(TransitionOptions::default().is_zero());
    assert!(active.iter().all(|options| !options.is_zero()));
}

#[test]
fn legacy_null_versions_match_the_same_checkpoint_and_bucket_ops_keep_their_meaning() {
    let modified = Timestamp::from_unix(1_700_000_000, 42).unwrap();
    let matched = DeleteAllMatch { version_id: "null".into(), mod_time: modified };
    let existing = FileInfo { version_id: String::new(), mod_time: modified, ..Default::default() };
    assert!(matched.matches(&existing));
    let other = FileInfo { version_id: VERSION.into(), ..existing };
    assert!(!matched.matches(&other));
    assert!(SRBucketDeleteOp::default().empty());
    assert!(NO_OP.empty());
    assert!(!PURGE.empty());
}

#[tokio::test]
async fn metadata_and_retention_hooks_can_be_installed_and_preserve_their_outcomes() {
    let mut options = ObjectOptions::default();
    options.set_eval_metadata_fn(eval_metadata_fn_sync(|metadata, error| {
        assert_eq!(error.unwrap().to_string(), "previous metadata unavailable");
        metadata.name = "updated".into();
        (decision(), None)
    }));
    let evaluate = options.eval_metadata_fn.take().unwrap();
    let failure = Some(anyhow::anyhow!("previous metadata unavailable"));
    let (metadata, replication, error) = evaluate(ObjectInfo::default(), failure).await;
    assert_eq!(metadata.name, "updated");
    assert!(replication.replicate_any());
    assert!(error.is_none());

    options.set_eval_retention_bypass_fn(Arc::new(|_, error| Box::pin(async move { error.map_or(Ok(()), Err) })));
    let bypass = options.eval_retention_bypass_fn.take().unwrap();
    let failure = Some(anyhow::anyhow!("a locked object is protected"));
    assert_eq!(bypass(metadata, failure).await.unwrap_err().to_string(), "a locked object is protected");
}
