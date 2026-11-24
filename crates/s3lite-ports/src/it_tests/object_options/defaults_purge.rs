use crate::cmd::engine_vocab::ObjectLockState;
use crate::cmd::object_api_interface::{
    BucketOptions, MakeBucketOptions, ObjectOptions, WALK_VERSIONS_SORT_ASC, WALK_VERSIONS_SORT_DESC, WalkOptions,
    eval_metadata_fn_sync,
};
use std::sync::Arc;
use crate::it_tests::object_options::constants::VID;
use crate::it_tests::object_options::delete_version::{expiry_purge, reason};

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
