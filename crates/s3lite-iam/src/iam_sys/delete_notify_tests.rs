use super::administration_tests::add_reader;
use super::startup_tests::register_identity_defaults;
use super::test_objects::MemoryObjects;
use crate::internal::{auth, config};
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::Arc;

fn object_iam() -> Arc<IAMSys> {
    register_identity_defaults();
    let app = Box::leak(Box::new(AppState::new()));
    *app.cells.cfg.server_config.write() = Some(config::new());
    *app.notify.notification_sys.write() = Some(Arc::new(NoPeers));
    let auth = AuthCtx::of(app);
    *auth.active_cred().write() = auth::create_credentials("unit-root", "unit-iam-signing-key").unwrap();
    Arc::new(new_iam_sys_with(auth))
}

async fn loaded_object_iam() -> (Arc<IAMSys>, Ctx, Arc<MemoryObjects>) {
    let iam = object_iam();
    let ctx = Ctx::background();
    let objects = Arc::new(MemoryObjects::default());
    iam.init_store(objects.clone(), None);
    iam.load(&ctx, true).await.unwrap();
    assert!(!iam.has_watcher());
    (iam, ctx, objects)
}

#[tokio::test]
async fn a_deletion_refused_before_the_commit_is_reported_exactly_as_the_store_said() {
    let (iam, ctx, _objects) = loaded_object_iam().await;

    let error = iam.delete_user(&ctx, "", true).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument));
}

#[tokio::test]
async fn a_replicated_revocation_older_than_the_record_keeps_the_user_and_publishes_the_boundary() {
    let (iam, ctx, _objects) = loaded_object_iam().await;
    add_reader(&iam, &ctx).await;
    let origin = Timestamp::from_secs_nanos(1_700_000_000, 0);

    iam.delete_user(&with_iam_replication_time(&ctx, origin.clone()), "report-reader", true).await.unwrap();

    let (user, found) = iam.get_user(&ctx, "report-reader").await;
    assert!(found, "the stale revocation must not delete the newer record");
    assert_eq!(user.revoked_before, origin);
}

#[tokio::test]
async fn a_committed_deletion_of_a_current_record_notifies_peers_and_succeeds() {
    let (iam, ctx, _objects) = loaded_object_iam().await;
    add_reader(&iam, &ctx).await;

    iam.delete_user(&ctx, "report-reader", true).await.unwrap();

    let (_, found) = iam.get_user(&ctx, "report-reader").await;
    assert!(!found);
}

#[tokio::test]
async fn a_cleanup_that_fails_after_the_commit_is_reported_without_undying_the_revocation() {
    use super::administration_tests::report_policy;

    let (iam, ctx, objects) = loaded_object_iam().await;
    add_reader(&iam, &ctx).await;
    iam.set_policy(&ctx, "reports", report_policy()).await.unwrap();
    iam.policy_db_set(&ctx, MappedPolicyKey { name: "report-reader", user_type: REG_USER, is_group: false }, "reports").await.unwrap();
    objects.fail_next_write(&get_mapped_policy_path("report-reader", REG_USER, false), StorageError::DiskNotFound);

    let error = iam.delete_user(&ctx, "report-reader", true).await.unwrap_err();

    let cleanup = error.downcast_ref::<IamCommittedCleanupError>().expect("the revocation committed and the cleanup failed");
    assert!(!cleanup.retained);
    let (_, found) = iam.get_user(&ctx, "report-reader").await;
    assert!(!found, "a failed cleanup cannot resurrect the revoked user");
}

#[tokio::test]
async fn a_policy_removal_that_arrives_from_a_peer_is_applied_rather_than_refused() {
    let (iam, ctx, _objects) = loaded_object_iam().await;

    let refusal = iam.delete_policy(&ctx, "readonly", true).await.unwrap_err();
    assert!(refusal.to_string().contains("inbuilt policy `readonly` not allowed to be deleted"),
        "a local administrator may not remove a built-in policy");

    let replicated = with_iam_replication_time(&ctx, Timestamp::from_secs_nanos(1_700_000_000, 0));
    let outcome = iam.delete_policy(&replicated, "readonly", true).await;

    assert!(!outcome.err().is_some_and(|error| error.to_string().contains("not allowed to be deleted")),
        "a removal the peer already performed is applied here, not refused a second time");
    assert!(iam.info_policy("readonly").is_ok(), "the built-in definition stays readable whatever the peer removed");
}

#[tokio::test]
async fn a_group_whose_policy_mapping_refused_to_go_away_is_still_removed_and_reported() {
    use super::administration_tests::report_policy;

    let (iam, ctx, objects) = loaded_object_iam().await;
    iam.add_users_to_group(&ctx, "report-team", Vec::new()).await.unwrap();
    iam.set_policy(&ctx, "reports", report_policy()).await.unwrap();
    iam.policy_db_set(&ctx, MappedPolicyKey { name: "report-team", user_type: REG_USER, is_group: true }, "reports").await.unwrap();
    objects.fail_next_write(&get_mapped_policy_path("report-team", REG_USER, true), StorageError::DiskNotFound);

    let (_, outcome) = iam.remove_users_from_group(&ctx, "report-team", Vec::new()).await;
    let error = outcome.unwrap_err();

    let cleanup = error.downcast_ref::<IamCommittedCleanupError>().expect("the group went away and its mapping cleanup did not");
    assert!(!cleanup.retained, "the group record itself was committed");
    assert!(iam.list_groups(&ctx).await.unwrap().iter().all(|group| group != "report-team"),
        "a cleanup that failed cannot bring the removed group back, so peers are told to reload it");
}
