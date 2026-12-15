use s3lite_iam_store::admin_types;
use s3lite_ports::ports::iam::MappedPolicyKey;
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_types::reloc::iam::{REG_USER, UpdateServiceAccountOpts};
use s3lite_ctx::Ctx;
use s3lite_types::domain::types::IamError;
use super::cache_notifications::peers;
use super::credential_workflows::{add_reader, local_iam_sys, service_credentials, session_credentials};
use super::policy_workflows::reports_policy;
use s3lite_iam_store::internal::auth;

#[tokio::test]
async fn user_and_key_listings_keep_regular_and_derived_accounts_separate() {
    let store = local_iam_sys();
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    store.add_service_account(&ctx, service_credentials("reader")).await.unwrap();
    let session = session_credentials(&store, "console-key", "reader", "console");
    store.set_temp_user(&ctx, "console-key", session, "").await.unwrap();

    let missing = store.get_user_info("missing").await.err().unwrap();
    assert!(s3lite_errkit::has(&missing, &IamError::NoSuchUser));
    let unnamed = store.get_user_info("").await.err().unwrap();
    assert!(s3lite_errkit::has(&unnamed, &RequestError::InvalidArgument));
    let no_bucket = store.get_bucket_users("").err().unwrap();
    assert!(s3lite_errkit::has(&no_bucket, &RequestError::InvalidArgument));

    assert_eq!(store.get_users().into_keys().collect::<Vec<_>>(), ["reader"]);
    assert!(store.list_service_accounts(&ctx, "").await.unwrap().is_empty());
    assert!(store.list_sts_accounts(&ctx, "").await.unwrap().is_empty());
    assert_eq!(store.list_service_accounts(&ctx, "reader").await.unwrap()[0].access_key, "service-key");
    assert_eq!(store.list_sts_accounts(&ctx, "reader").await.unwrap()[0].access_key, "console-key");
    let mut derived: Vec<_> = store.get_sts_and_service_accounts().into_iter().map(|credential| credential.access_key).collect();
    derived.sort();
    assert_eq!(derived, ["console-key", "service-key"]);
}

#[tokio::test]
async fn an_empty_identity_notification_cannot_change_cached_users_or_mappings() {
    let store = local_iam_sys();
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    let cached_at = store.rlock().updated_at.clone();

    for rejected in [
        store.user_notification_handler(&ctx, "", REG_USER).await,
        store.user_deletion_notification_handler(&ctx, "").await,
        store.policy_mapping_notification_handler(&ctx, "", false, REG_USER).await,
    ] {
        assert!(s3lite_errkit::has(&rejected.unwrap_err(), &RequestError::InvalidArgument));
    }
    assert_eq!(store.rlock().updated_at, cached_at);
    assert!(store.get_user("reader").1);
}

#[tokio::test]
async fn a_group_policy_notice_refreshes_only_the_groups_policy_mapping() {
    let (writer, peer) = peers();
    let ctx = Ctx::background();
    add_reader(&writer, &ctx, "reader").await;
    writer.add_users_to_group(&ctx, "reports-team", vec!["reader".into()]).await.unwrap();
    writer.set_policy(&ctx, "reports", reports_policy()).await.unwrap();
    let key = MappedPolicyKey { name: "reports-team", user_type: REG_USER, is_group: true };
    writer.policy_db_set(&ctx, key, "reports").await.unwrap();

    peer.policy_mapping_notification_handler(&ctx, key.name, key.is_group, key.user_type).await.unwrap();
    assert_eq!(peer.get_mapped_policy(key.name, true).0.policies, "reports");
    assert!(!peer.get_mapped_policy(key.name, false).1);

    writer.policy_db_set(&ctx, key, "").await.unwrap();
    peer.policy_mapping_notification_handler(&ctx, key.name, key.is_group, key.user_type).await.unwrap();
    assert!(!peer.get_mapped_policy(key.name, true).1);
}

#[tokio::test]
async fn a_group_policy_by_itself_lists_the_user_for_the_bucket_granted_to_the_group() {
    let store = local_iam_sys();
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    store.add_users_to_group(&ctx, "report-team", vec!["reader".into()]).await.unwrap();
    store.set_policy(&ctx, "reports", reports_policy()).await.unwrap();
    let group = MappedPolicyKey { name: "report-team", user_type: REG_USER, is_group: true };
    store.policy_db_set(&ctx, group, "reports").await.unwrap();

    assert!(store.get_bucket_users("unrelated").unwrap().is_empty());
    let users = store.get_bucket_users("reports").unwrap();
    assert_eq!(users.get("reader").map(|entry| entry.policy_name.as_str()), Some("reports"));
}

#[tokio::test]
async fn service_account_status_accepts_both_admin_names_and_native_status_values() {
    let store = local_iam_sys();
    let ctx = Ctx::background();
    add_reader(&store, &ctx, "reader").await;
    store.add_service_account(&ctx, service_credentials("reader")).await.unwrap();

    for (requested, stored) in [
        (auth::ACCOUNT_OFF.to_owned(), auth::ACCOUNT_OFF),
        (auth::ACCOUNT_ON.to_owned(), auth::ACCOUNT_ON),
        (admin_types::ACCOUNT_DISABLED.to_string(), auth::ACCOUNT_OFF),
        (admin_types::ACCOUNT_ENABLED.to_string(), auth::ACCOUNT_ON),
    ] {
        store.update_service_account(&ctx, "service-key", UpdateServiceAccountOpts {
            status: requested,
            ..Default::default()
        }).await.unwrap();
        let accounts = store.list_service_accounts(&ctx, "reader").await.unwrap();
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].status, stored);
    }
}
