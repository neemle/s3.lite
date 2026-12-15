use s3lite_iam_store::AuthPorts;
use s3lite_iam_store::{GroupMemberRemoval, admin_types};
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_types::reloc::iam::{REG_USER, STS_USER, get_mapped_policy_path, get_user_identity_path};
use crate::etcd::local_etcd;
use s3lite_ctx::Ctx;
use s3lite_types::domain::types::IamError;
use super::credential_workflows::{add_reader, local_iam_sys, service_credentials, session_credentials};
use super::policy_workflows::reports_policy;
use super::store_workflows::initialized_store;
use s3lite_iam_store::internal::auth;

#[tokio::test]
async fn a_notification_for_a_damaged_stored_identity_keeps_the_read_error_and_the_cache() {
    let (backend, _) = local_etcd();
    let client = backend.client.clone();
    let store = initialized_store(backend);
    let ctx = Ctx::background();
    client.put(&get_user_identity_path("reader", REG_USER), b"{", None).await.unwrap();

    let error = store.user_notification_handler(&ctx, "reader", REG_USER).await.unwrap_err();
    assert!(!s3lite_errkit::has(&error, &IamError::NoSuchUser), "{error:#}");
    assert!(!store.get_user("reader").1);
}

#[tokio::test]
async fn a_notification_for_a_live_user_reports_a_failed_policy_mapping_read() {
    let (backend, _) = local_etcd();
    let client = backend.client.clone();
    let store = initialized_store(backend);
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    client.put(&get_mapped_policy_path("reader", REG_USER, false), b"{", None).await.unwrap();

    let error = store.user_notification_handler(&ctx, "reader", REG_USER).await.unwrap_err();
    assert!(!s3lite_errkit::has(&error, &IamError::NoSuchPolicy), "{error:#}");
    assert!(store.get_user("reader").1);
}

#[tokio::test]
async fn a_notification_for_a_vanished_user_drops_it_and_its_group_membership_from_the_cache() {
    let (backend, _) = local_etcd();
    let client = backend.client.clone();
    let store = initialized_store(backend);
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    store.add_users_to_group(&ctx, "readers", vec!["reader".into()]).await.unwrap();
    assert_eq!(store.get_user_info("reader").await.unwrap().member_of, ["readers"]);

    client.delete(&get_user_identity_path("reader", REG_USER)).await.unwrap();
    store.user_notification_handler(&ctx, "reader", REG_USER).await.unwrap();

    assert!(!store.get_user("reader").1);
    assert!(store.get_group_description("readers").await.unwrap().members.is_empty());
}

#[tokio::test]
async fn a_temporary_credential_of_a_parent_this_node_never_loaded_uses_the_sts_mapping() {
    let (writer, peer) = super::cache_notifications::peers();
    let ctx = Ctx::background();
    add_reader(&writer, &ctx, "reader").await;
    writer.set_policy(&ctx, "reports", reports_policy()).await.unwrap();
    let token = session_credentials(&writer, "report-token", "reader", "report-job");
    writer.set_temp_user(&ctx, "report-token", token, "reports").await.unwrap();

    peer.user_notification_handler(&ctx, "report-token", STS_USER).await.unwrap();
    let (identity, found) = peer.get_user("report-token");
    assert!(found && identity.credentials.parent_user == "reader");
    assert!(peer.policy_db_get("report-token", &[]).await.unwrap().is_empty(), "a session key has no mapping of its own");
    assert_eq!(peer.policy_db_get("reader", &[]).await.unwrap(), ["reports"], "the parent's mapping is the one issued to the token");
}

#[tokio::test]
async fn an_empty_access_key_and_an_invalid_temporary_credential_are_rejected_before_any_write() {
    let store = local_iam_sys();
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;

    let delete_error = store.delete_user(&ctx, "", REG_USER).await.unwrap_err();
    assert!(s3lite_errkit::has(&delete_error, &RequestError::InvalidArgument));

    let mut missing_parent = session_credentials(&store, "report-token", "reader", "report-job");
    missing_parent.parent_user.clear();
    for (key, credentials, reason) in [
        ("", session_credentials(&store, "report-token", "reader", "report-job"), "empty key"),
        ("no-parent", missing_parent, "no parent"),
    ] {
        let error = store.set_temp_user(&ctx, key, credentials, "").await.unwrap_err();
        assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "{reason}: {error:#}");
    }
    assert!(store.list_access_keys(&ctx).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_store_with_a_singleflight_group_forgets_the_in_flight_lookup_of_a_key() {
    let (writer, peer) = super::cache_notifications::peers();
    let ctx = Ctx::background();
    assert!(peer.group.is_some() && peer.policy.is_some());
    peer.forget_in_flight("report-token");
    add_reader(&writer, &ctx, "reader").await;
    let token = session_credentials(&writer, "report-token", "reader", "report-job");
    writer.set_temp_user(&ctx, "report-token", token, "").await.unwrap();
    peer.user_notification_handler(&ctx, "report-token", STS_USER).await.unwrap();
    assert!(peer.get_user("report-token").1);
}

#[tokio::test]
async fn a_failed_durable_delete_in_a_token_revocation_is_reported_and_keeps_the_cached_account() {
    let (backend, transport) = local_etcd();
    let store = initialized_store(backend);
    *store.auth.active_cred().write() = auth::create_credentials("local-root", crate::keys::signing_key()).unwrap();
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    let token = session_credentials(&store, "report-token", "reader", "report-job");
    store.set_temp_user(&ctx, "report-token", token, "").await.unwrap();

    let target = format!("tenant/{}", get_user_identity_path("report-token", STS_USER)).into_bytes();
    *transport.write_failure.lock().unwrap() = Some((target, std::io::ErrorKind::ConnectionReset));
    let (committed, error) = store.revoke_tokens(&ctx, "reader", "").await;
    assert!(committed.is_empty(), "the only token of this parent is the one whose delete failed");
    let error = error.expect("a durable delete that failed is reported");
    assert!(error.to_string().contains("connection reset"), "{error:#}");
    assert!(store.get_user("report-token").1);

    let (nothing, empty) = store.revoke_tokens(&ctx, "", "").await;
    assert!(nothing.is_empty(), "a revocation that never started committed nothing");
    assert!(s3lite_errkit::has(&empty.unwrap(), &RequestError::InvalidArgument));
}

#[tokio::test]
async fn reading_policies_without_a_name_is_rejected_and_group_policies_are_added_once() {
    let store = local_iam_sys();
    let ctx = Ctx::background();
    let no_name = store.policy_db_get("", &[]).await.unwrap_err();
    assert!(s3lite_errkit::has(&no_name, &RequestError::InvalidArgument));

    add_reader(&store, &ctx, "reader").await;
    store.set_policy(&ctx, "reports", reports_policy()).await.unwrap();
    store.set_policy(&ctx, "audit", reports_policy()).await.unwrap();
    store.policy_db_set(&ctx, MappedPolicyKey { name: "reader", user_type: REG_USER, is_group: false }, "reports").await.unwrap();
    store.add_users_to_group(&ctx, "readers", vec!["reader".into()]).await.unwrap();
    store.policy_db_set(&ctx, MappedPolicyKey { name: "readers", user_type: REG_USER, is_group: true }, "audit,reports").await.unwrap();

    let mut names = store.policy_db_get("reader", &["readers".to_owned()]).await.unwrap();
    names.sort();
    assert_eq!(names, ["audit", "reports"]);
}

#[tokio::test]
async fn removing_members_of_an_absent_group_is_refused_and_an_unrelated_member_keeps_its_memberships() {
    let store = local_iam_sys();
    let ctx = Ctx::background();
    {
        let mut cache = store.lock().await;
        let error = store.remove_members_from_group(&ctx, &mut cache, GroupMemberRemoval::new("readers", &["reader".to_owned()], true)).await.unwrap_err();
        assert!(s3lite_errkit::has(&error, &IamError::NoSuchGroup));
    }

    add_reader(&store, &ctx, "reader").await;
    store.add_users_to_group(&ctx, "readers", vec!["reader".into()]).await.unwrap();
    {
        let mut cache = store.lock().await;
        store.remove_members_from_group(&ctx, &mut cache, GroupMemberRemoval::new("readers", &["outsider".to_owned()], true)).await.unwrap();
    }
    assert_eq!(store.get_group_description("readers").await.unwrap().members, ["reader"]);
    assert_eq!(store.get_user_info("reader").await.unwrap().member_of, ["readers"]);
}

#[tokio::test]
async fn deleting_users_removes_the_regular_user_with_the_service_account_and_token_it_derived() {
    let store = local_iam_sys();
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    store.add_service_account(&ctx, service_credentials("reader")).await.unwrap();
    let token = session_credentials(&store, "report-token", "reader", "report-job");
    store.set_temp_user(&ctx, "report-token", token, "").await.unwrap();
    assert_eq!(store.list_access_keys(&ctx).await.unwrap().len(), 2, "a list of access keys names the token and the service account only");

    store.delete_users(&ctx, vec!["reader".into()]).await.unwrap();
    assert!(store.list_access_keys(&ctx).await.unwrap().is_empty());
    assert!(!store.get_user("service-key").1);
    assert!(!store.get_user("report-token").1);
}

#[tokio::test]
async fn a_cached_service_account_is_not_replaced_by_a_user_of_the_same_key() {
    let store = local_iam_sys();
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    store.add_service_account(&ctx, service_credentials("reader")).await.unwrap();

    let error = store.add_user(&ctx, "service-key", admin_types::AddOrUpdateUserReq {
        secret_key: "unit-test-reader-secret".into(),
        status: admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    }).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::IAMActionNotAllowed),
        "a user record under a service account key would replace the cached account and leave the stored one behind: {error:#}");
    assert!(store.get_user("service-key").1, "the service account keeps its cached record");
    assert!(store.rlock().iam_users_map.get("service-key").is_some_and(|identity| identity.credentials.is_service_account()),
        "the refusal leaves the cached service account as it was");
}
