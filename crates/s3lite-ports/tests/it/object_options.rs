//! The option structs of the object layer and the helper logic they carry.
use crate::common::{ctx, FakeRWLocker};
use s3lite_time::Timestamp;
use s3lite_bucket_rules::internal::bucket::replication;
use s3lite_ports::cmd::engine_vocab::{
    DeleteAllMatch, DeleteAllResult, delete_all_version_id, ObjectLockState, MARK_DELETE, NO_OP, PURGE, SRBucketDeleteOp,
};
use s3lite_ports::cmd::object_api_interface::{
    eval_metadata_fn_sync, BucketOptions, DeleteBucketOptions, ExpirationOptions, MakeBucketOptions, ObjectOptions,
    TransitionOptions, WalkOptions, WALK_VERSIONS_SORT_ASC, WALK_VERSIONS_SORT_DESC,
};
use s3lite_types::reloc::replication::{new_replicate_target_decision, ReplicateDecision};
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use s3lite_types::cmd::{FileInfo, ObjectInfo};
use std::sync::Arc;

const ARN: &str = "arn:minio:replication::id:dest";
const VID: &str = "7f1c9a0e-0000-4000-8000-000000000001";

fn decision(replicate: bool) -> ReplicateDecision {
    let mut replicate_decision = ReplicateDecision::default();
    replicate_decision.set(new_replicate_target_decision(ARN, replicate, false));
    replicate_decision
}

#[test]
fn set_replica_status_records_status_and_a_timestamp() {
    let mut object_options = ObjectOptions::default();
    assert!(object_options.delete_replication.replica_time_stamp.is_zero());
    object_options.set_replica_status(replication::REPLICA.clone());
    assert_eq!(object_options.delete_replication.replica_status, *replication::REPLICA);
    assert!(!object_options.delete_replication.replica_time_stamp.is_zero(), "the timestamp is set together with the status");
}

#[test]
fn a_delete_without_version_id_marks_the_delete_marker_pending() {
    let mut object_options = ObjectOptions::default();
    object_options.set_delete_replication_state(decision(true), "");
    // no version id: the delete marker is what replicates
    assert_eq!(object_options.delete_replication.replication_status_internal, format!("{ARN}=PENDING;"));
    assert!(object_options.delete_replication.targets.contains_key(ARN));
    assert_eq!(object_options.delete_replication.version_purge_status_internal, "");
    assert_eq!(object_options.delete_marker_replication_status(), *replication::PENDING);
    assert!(object_options.version_purge_status().empty());
}

#[test]
fn a_delete_of_a_version_marks_the_purge_pending() {
    let mut object_options = ObjectOptions { version_id: VID.to_string(), ..Default::default() };
    object_options.set_delete_replication_state(decision(true), VID);
    assert_eq!(object_options.delete_replication.version_purge_status_internal, format!("{ARN}=PENDING;"));
    assert!(object_options.delete_replication.purge_targets.contains_key(ARN));
    assert_eq!(object_options.delete_replication.replication_status_internal, "");
    assert!(!object_options.version_purge_status().empty());
}

#[test]
fn a_target_that_does_not_replicate_leaves_the_state_empty() {
    let mut object_options = ObjectOptions::default();
    object_options.set_delete_replication_state(decision(false), "");
    assert_eq!(object_options.delete_replication.replication_status_internal, "");
    assert!(object_options.delete_marker_replication_status().empty());
}

#[test]
fn put_replication_state_reads_the_reserved_status_header_only() {
    let mut object_options = ObjectOptions::default();
    assert_eq!(object_options.put_replication_state().replication_status_internal, "", "no header, no state");
    object_options.user_defined.insert("x-amz-meta-other".to_string(), "v".to_string());
    assert_eq!(object_options.put_replication_state().replication_status_internal, "");
    let key = format!("{}replication-status", s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER);
    object_options.user_defined.insert(key, format!("{ARN}=COMPLETED;"));
    let state = object_options.put_replication_state();
    assert_eq!(state.replication_status_internal, format!("{ARN}=COMPLETED;"));
    assert!(state.targets.contains_key(ARN));
}

fn not_a_purge_variants() -> Vec<ObjectOptions> {
    vec![
        ObjectOptions::default(),
        ObjectOptions { version_id: NULL_VERSION_ID.to_string(), ..Default::default() },
        ObjectOptions { version_id: "not-a-uuid".to_string(), ..Default::default() },
        ObjectOptions { version_id: "00000000-0000-0000-0000-000000000000".to_string(), ..Default::default() },
        ObjectOptions { version_id: VID.to_string(), delete_marker: true, ..Default::default() },
        ObjectOptions { version_id: VID.to_string(), delete_prefix: true, ..Default::default() },
        ObjectOptions { version_id: VID.to_string(), data_movement: true, ..Default::default() },
        ObjectOptions { version_id: VID.to_string(), incl_free_versions: true, ..Default::default() },
        ObjectOptions {
            version_id: VID.to_string(),
            expiration: ExpirationOptions { expire: true, ..Default::default() },
            ..Default::default()
        },
        ObjectOptions {
            version_id: VID.to_string(),
            transition: TransitionOptions { tier: "COLD".to_string(), ..Default::default() },
            ..Default::default()
        },
    ]
}

#[test]
fn version_purge_is_physical_removal_of_one_real_version() {
    let base = ObjectOptions { version_id: VID.to_string(), ..Default::default() };
    assert!(base.is_version_purge(), "a real version id without replication state is a purge");
    let variants = not_a_purge_variants();
    for (i, not_a_purge) in variants.iter().enumerate() {
        assert!(!not_a_purge.is_version_purge(), "variant {i}");
    }
    // a pending replication of the version makes the delete an update of the replication state, not a purge
    let mut pending = base.clone();
    pending.delete_replication.version_purge_status_internal = format!("{ARN}=PENDING;");
    assert!(!pending.is_version_purge());
    let mut dm_pending = base;
    dm_pending.delete_replication.replication_status_internal = format!("{ARN}=PENDING;");
    assert!(!dm_pending.is_version_purge());
}

fn expiry_purge() -> ObjectOptions {
    ObjectOptions { delete_all_versions: true, expiration: ExpirationOptions { expire: true, ..Default::default() }, ..Default::default() }
}

fn reason(object_options: ObjectOptions) -> String {
    object_options.delete_all_invalid().unwrap_err().to_string()
}

fn assert_invalid_with(set: fn(&mut ObjectOptions), expected: &str) {
    let mut value = expiry_purge();
    set(&mut value);
    assert!(reason(value).contains(expected));
}

fn assert_single_option_rules() {
    assert_invalid_with(|value| value.delete_prefix = true, "not a prefix delete");
    assert_invalid_with(|value| value.delete_prefix_object = true, "not a prefix delete");
    assert_invalid_with(|value| value.version_id = "v".to_string(), "no single version");
    assert_invalid_with(|value| value.data_movement = true, "moves no data");
}

fn assert_option_group_rules() {
    let delete_marker_setters: [fn(&mut ObjectOptions); 3] = [
        |value| value.delete_marker = true,
        |value| value.versioned = true,
        |value| value.version_suspended = true,
    ];
    for set in delete_marker_setters {
        assert_invalid_with(set, "no delete marker");
    }
    let other_delete_setters: [fn(&mut ObjectOptions); 4] = [
        |value| value.replication_request = true,
        |value| value.expiration.checked_all_pools = true,
        |value| value.transition.tier = "T".to_string(),
        |value| value.incl_free_versions = true,
    ];
    for set in other_delete_setters {
        assert_invalid_with(set, "options of other deletes");
    }
}

fn assert_approval_rules() {
    // exactly one approval: either the ILM expiry or a batch match
    assert_invalid_with(|value| value.expiration.expire = false, "exactly one approval");
    assert_invalid_with(|value| value.delete_all_latest = Some(Arc::new(DeleteAllMatch::default())), "exactly one approval");
    // a batch purge must come with its authorizer, and only a batch purge
    let batch_without_authorizer = ObjectOptions {
        delete_all_versions: true,
        delete_all_latest: Some(Arc::new(DeleteAllMatch::default())),
        ..Default::default()
    };
    assert!(reason(batch_without_authorizer).contains("authorizes the versions it deletes"));
}

#[test]
fn delete_all_versions_options_are_validated_one_rule_at_a_time() {
    assert!(expiry_purge().delete_all_invalid().is_ok());
    assert!(reason(ObjectOptions::default()).contains("only a purge of all versions"));

    assert_single_option_rules();
    assert_option_group_rules();
    assert_approval_rules();
}

#[test]
fn transition_options_are_zero_only_when_every_field_is() {
    assert!(TransitionOptions::default().is_zero());
    let setters: Vec<Box<dyn Fn(&mut TransitionOptions)>> = vec![
        Box::new(|token| token.status = "complete".to_string()),
        Box::new(|token| token.tier = "COLD".to_string()),
        Box::new(|token| token.e_tag = "e".to_string()),
        Box::new(|token| token.expire_restored = true),
        Box::new(|token| token.restore_date = "d".to_string()),
        Box::new(|token| token.restore_expiry = Timestamp::now()),
        Box::new(|token| token.restore_request = Some(Arc::new(Default::default()))),
        Box::new(|token| token.attempt = Some(Arc::new(Default::default()))),
        Box::new(|token| {
            let owner_ctx = ctx().child();
            token.owner = Some(Arc::new(s3lite_ports::cmd::engine_vocab::RestoreOwner::new(
                Arc::new(FakeRWLocker::default()),
                Default::default(),
                owner_ctx.clone(),
                owner_ctx,
            )));
        }),
    ];
    for (i, f) in setters.iter().enumerate() {
        let mut token = TransitionOptions::default();
        f(&mut token);
        assert!(!token.is_zero(), "setter {i}");
    }
}

#[tokio::test]
async fn a_synchronous_metadata_evaluation_becomes_an_async_callback() {
    let f = eval_metadata_fn_sync(|oi, error| {
        oi.size += 1;
        (ReplicateDecision::default(), error)
    });
    let (oi, dsc, error) = f(ObjectInfo { size: 41, ..Default::default() }, None).await;
    assert_eq!(oi.size, 42, "the evaluation may update the object info, which is handed back");
    assert!(!dsc.replicate_any());
    assert!(error.is_none());
    let (_, _, error) = f(ObjectInfo::default(), Some(anyhow::anyhow!("boom"))).await;
    assert_eq!(error.unwrap().to_string(), "boom");
    let mut object_options = ObjectOptions::default();
    assert!(object_options.eval_metadata_fn.is_none());
    object_options.set_eval_metadata_fn(f);
    assert!(object_options.eval_metadata_fn.is_some());
}

#[test]
fn delete_all_match_compares_null_version_and_mod_time() {
    let test_now = Timestamp::now();
    let delete_all_match = DeleteAllMatch { version_id: String::new(), mod_time: test_now };
    let null_fi = FileInfo { version_id: NULL_VERSION_ID.to_string(), mod_time: test_now, ..Default::default() };
    assert!(delete_all_match.matches(&null_fi), "the empty id and the literal null version are the same version");
    let empty_fi = FileInfo { version_id: String::new(), mod_time: test_now, ..Default::default() };
    assert!(delete_all_match.matches(&empty_fi));
    let other_version = FileInfo { version_id: "v2".to_string(), mod_time: test_now, ..Default::default() };
    assert!(!delete_all_match.matches(&other_version));
    let other_time = FileInfo { version_id: String::new(), mod_time: Timestamp::default(), ..Default::default() };
    assert!(!delete_all_match.matches(&other_time));
    assert_eq!(delete_all_version_id(""), NULL_VERSION_ID);
    assert_eq!(delete_all_version_id("abc"), "abc");
    let delete_all_result = DeleteAllResult::default();
    assert_eq!((delete_all_result.removed, delete_all_result.markers, delete_all_result.started, delete_all_result.complete), (0, 0, false, false));
}

#[test]
fn site_replication_bucket_delete_ops() {
    assert!(SRBucketDeleteOp::default().empty());
    assert!(NO_OP.empty(), "NoOp means no action, so it counts as unset");
    assert!(!MARK_DELETE.empty());
    assert!(!PURGE.empty());
    assert_eq!((&*MARK_DELETE.0, &*PURGE.0, &*NO_OP.0), ("MarkDelete", "Purge", "NoOp"));
    // the op serializes as a bare string (serde transparent), as in the Go JSON
    assert_eq!(serde_json::to_string(&MARK_DELETE).unwrap(), "\"MarkDelete\"");
    let back: SRBucketDeleteOp = serde_json::from_str("\"Purge\"").unwrap();
    assert_eq!(back, PURGE);
    let options = DeleteBucketOptions { sr_delete_op: MARK_DELETE, force: true, ..Default::default() };
    assert!(options.force && !options.sr_delete_op.empty());
}

#[test]
fn defaults_of_the_option_structs() {
    let object_lock_state = ObjectLockState::default();
    assert!(object_lock_state.mode.is_empty() && object_lock_state.retain_until.is_empty() && object_lock_state.legal_hold.is_empty());
    assert_eq!((WALK_VERSIONS_SORT_ASC, WALK_VERSIONS_SORT_DESC), (0, 1));
    let w = WalkOptions::default();
    assert_eq!((w.limit, w.latest_only, w.versions_sort), (0, false, WALK_VERSIONS_SORT_ASC));
    assert!(w.filter.is_none());
    let make_bucket_options = MakeBucketOptions::default();
    assert!(!make_bucket_options.lock_enabled && !make_bucket_options.versioning_enabled && !make_bucket_options.force_create);
    let bucket_options = BucketOptions::default();
    assert!(!bucket_options.deleted && !bucket_options.cached && !bucket_options.no_metadata);
}

#[test]
fn a_completed_purge_stays_a_purge_and_a_replica_delete_needs_a_replication_request() {
    let base = ObjectOptions { version_id: VID.to_string(), ..Default::default() };
    let mut complete = base.clone();
    complete.delete_replication.version_purge_status_internal = "COMPLETE".to_string();
    assert!(complete.is_version_purge());

    let mut replica = base.clone();
    replica.delete_replication.replication_status_internal = "REPLICA".to_string();
    assert!(!replica.is_version_purge(), "a replica of a delete marker is no purge on its own");
    replica.replication_request = true;
    assert!(replica.is_version_purge(), "a request of a replication peer purges the replica");

    let mut each_check = vec![expiry_purge(); 3];
    each_check[0].check_precond_fn = Some(Arc::new(|_| Box::pin(async { false })));
    each_check[1].eval_metadata_fn = Some(eval_metadata_fn_sync(|_, _| (Default::default(), None)));
    each_check[2].eval_retention_bypass_fn = Some(Arc::new(|_, _| Box::pin(async { Ok(()) })));
    for (index, options) in each_check.into_iter().enumerate() {
        assert!(reason(options).contains("options of other deletes"), "callback {index}");
    }
}

#[test]
fn a_version_whose_purge_is_still_pending_is_no_purge() {
    let mut pending = ObjectOptions { version_id: VID.to_string(), ..Default::default() };
    pending.delete_replication.version_purge_status_internal = "PENDING".to_string();
    assert!(!pending.is_version_purge());
}
