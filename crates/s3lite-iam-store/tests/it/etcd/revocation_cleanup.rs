use s3lite_iam_store::with_iam_replication_time;
use s3lite_iam_store::{IamCommittedCleanupError, IamRevisionError};
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_types::reloc::iam::{REG_USER, STS_USER, get_mapped_policy_path, get_user_identity_path};
use crate::etcd::local_etcd;
use s3lite_ctx::Ctx;
use s3lite_types::domain::types::IamError;
use super::credential_workflows::{add_reader, local_iam_sys, service_credentials, session_credentials};
use super::policy_workflows::reports_policy;
use super::store_workflows::initialized_store;
use s3lite_time::Timestamp;

#[tokio::test]
async fn failed_mapping_cleanup_still_commits_the_user_revocation_and_can_be_retried() {
    let (backend, transport) = local_etcd();
    let store = initialized_store(backend);
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    store.set_policy(&ctx, "reports", reports_policy()).await.unwrap();
    let key = MappedPolicyKey { name: "reader", user_type: REG_USER, is_group: false };
    store.policy_db_set(&ctx, key, "reports").await.unwrap();
    let path = get_mapped_policy_path(key.name, key.user_type, key.is_group);
    let target = format!("tenant/{path}").into_bytes();
    *transport.write_failure.lock().unwrap() = Some((target, std::io::ErrorKind::ConnectionReset));

    let error = store.delete_user(&ctx, "reader", REG_USER).await.unwrap_err();
    let cleanup = error.downcast_ref::<IamCommittedCleanupError>().unwrap();
    assert!(!cleanup.retained);
    assert!(cleanup.to_string().starts_with("IAM revocation committed; cleanup failed:"));
    assert!(!store.get_user("reader").1);
    let identity_path = get_user_identity_path("reader", REG_USER);
    let before_retry = store.revision_index().get(&identity_path);
    assert!(before_retry.deleted);

    store.delete_user(&ctx, "reader", REG_USER).await.unwrap();
    let after_retry = store.revision_index().get(&identity_path);
    assert_eq!(after_retry.revoked_before, before_retry.revoked_before);
    assert!(store.revision_index().get(&path).deleted);
}

#[tokio::test]
async fn a_peer_revocation_can_arrive_before_its_immutable_sts_identity() {
    let store = local_iam_sys();
    let ctx = Ctx::background();
    let origin = Timestamp::from_secs_nanos(1_700_000_005, 0);
    let expires = Timestamp::now() + std::time::Duration::from_secs(900);
    let replicated = with_iam_replication_time(&ctx, origin);
    store.revoke_temp_user(&replicated, "pending-sts-key", expires.clone()).await.unwrap();
    let path = get_user_identity_path("pending-sts-key", STS_USER);
    assert_eq!(store.revision_index().get(&path).expires_at, expires);
    let temp = session_credentials(&store, "pending-sts-key", "local-root", "report-job");
    let create = with_iam_replication_time(&ctx, Timestamp::from_secs_nanos(1_700_000_009, 0));
    let error = store.set_temp_user(&create, "pending-sts-key", temp, "").await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamRevisionError::StaleUpdate));
    assert!(!store.get_user("pending-sts-key").1);
}

#[tokio::test]
async fn an_sts_parent_policy_is_saved_only_when_the_requested_policy_exists() {
    let store = local_iam_sys();
    let ctx = Ctx::background();
    let parent = "directory-reader";
    let token = session_credentials(&store, "report-token", parent, "report-job");
    let error = store.set_temp_user(&ctx, "report-token", token.clone(), "reports").await.unwrap_err();
    assert!(error.to_string().contains(&IamError::NoSuchPolicy.to_string()));
    assert!(!store.get_user("report-token").1);

    store.set_policy(&ctx, "reports", reports_policy()).await.unwrap();
    store.set_temp_user(&ctx, "report-token", token, "reports").await.unwrap();
    let mappings = store.get_all_sts_user_mappings(None).await.unwrap();
    assert_eq!(mappings.get(parent).map(String::as_str), Some("reports"));
    assert!(!mappings.contains_key("report-token"));
}

#[tokio::test]
async fn a_delayed_parent_revocation_drops_old_children_and_keeps_the_recreated_parent_grants() {
    let store = local_iam_sys();
    let ctx = Ctx::background();
    let origin = |offset: i64| Timestamp::from_secs_nanos(1_700_000_000 + offset, 0);
    let event = |offset| with_iam_replication_time(&ctx, origin(offset));
    add_reader(&store, &event(10), "reader").await;
    store.add_service_account(&event(6), service_credentials("reader")).await.unwrap();
    store.add_users_to_group(&event(11), "readers", vec!["reader".into()]).await.unwrap();
    store.set_policy(&ctx, "reports", reports_policy()).await.unwrap();
    let key = MappedPolicyKey { name: "reader", user_type: REG_USER, is_group: false };
    store.policy_db_set(&event(11), key, "reports").await.unwrap();

    let result = store.delete_user(&event(7), "reader", REG_USER).await.unwrap_err();
    assert!(s3lite_errkit::has(&result, &IamRevisionError::RevocationRetained));
    let (user, found) = store.get_user("reader");
    assert!(found);
    assert_eq!(user.updated_at, origin(10));
    assert_eq!(user.revoked_before, origin(7));
    assert!(!store.get_user("service-key").1);
    assert_eq!(store.policy_db_get("reader", &[]).await.unwrap(), ["reports"]);
    assert_eq!(store.get_group_description("readers").await.unwrap().members, ["reader"]);
}
