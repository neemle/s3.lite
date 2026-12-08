use super::administration_tests::{add_reader, report_policy};
use super::authorization_tests::signed_temporary_key;
use super::test_support::{iam_before_first_load, iam_over_client, outage_client, stored_iam_for};
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::Arc;
use std::sync::atomic::Ordering;

fn user_request(secret: &str) -> admin_types::AddOrUpdateUserReq {
    admin_types::AddOrUpdateUserReq { secret_key: secret.to_owned(), status: admin_types::ACCOUNT_ENABLED, ..Default::default() }
}

fn service_account_opts() -> NewServiceAccountOpts {
    NewServiceAccountOpts { access_key: "audit-service".into(), secret_key: "unit-audit-secret".into(), ..Default::default() }
}

// A store that answers while the IAM config is loaded and then refuses every write.
async fn iam_with_an_outage_store() -> (IAMSys, Arc<crate::iam_sys::test_support::OutageRecords>) {
    let (client, records) = outage_client();
    let iam = iam_over_client(client, SRV_USERS_SYS_TYPE.get()).await;
    (iam, records)
}

fn assert_refused_write(error: anyhow::Error, what: &str) {
    assert!(format!("{error:#}").contains("etcd write unavailable"), "{what} must report the write the store refused, got {error:#}");
}

fn assert_refused_read(error: anyhow::Error, what: &str) {
    assert!(format!("{error:#}").contains("etcd read unavailable"), "{what} must report the read the store refused, got {error:#}");
}

#[tokio::test]
async fn every_iam_change_reports_the_write_the_store_refused() {
    let (iam, records) = iam_with_an_outage_store().await;
    let ctx = Ctx::background();
    iam.create_user(&ctx, "report-reader", user_request("unit-report-reader-key")).await.unwrap();
    iam.new_service_account(&ctx, "report-reader", Vec::new(), service_account_opts()).await.unwrap();
    iam.set_policy(&ctx, "read-reports", report_policy()).await.unwrap();
    iam.add_users_to_group(&ctx, "report-team", vec!["report-reader".into()]).await.unwrap();
    iam.create_user(&ctx, "second-reader", user_request("unit-second-reader-key")).await.unwrap();

    records.refusing.store(true, Ordering::Relaxed);
    assert_refused_write(iam.create_user(&ctx, "second-reader", user_request("unit-second-reader-key")).await.unwrap_err(), "create_user");
    assert_refused_write(iam.set_user_status(&ctx, "report-reader", admin_types::ACCOUNT_DISABLED).await.unwrap_err(), "set_user_status");
    assert_refused_write(iam.add_users_to_group(&ctx, "report-team", vec!["second-reader".into()]).await.unwrap_err(), "add_users_to_group");
    assert_refused_write(iam.set_group_status(&ctx, "report-team", false).await.unwrap_err(), "set_group_status");
    assert_refused_write(iam.set_policy(&ctx, "read-more", report_policy()).await.unwrap_err(), "set_policy");
    assert_refused_write(iam.update_service_account(&ctx, "audit-service", UpdateServiceAccountOpts { name: "renamed".into(), ..Default::default() }).await.unwrap_err(), "update_service_account");
    assert_refused_write(iam.new_service_account(&ctx, "report-reader", Vec::new(), NewServiceAccountOpts { access_key: "second-service".into(), secret_key: "unit-second-secret".into(), ..Default::default() }).await.unwrap_err(), "new_service_account");

    records.refusing_deletes.store(true, Ordering::Relaxed);
    assert_refused_write(iam.delete_policy(&ctx, "read-reports", true).await.unwrap_err(), "delete_policy");
    assert_refused_write(iam.delete_service_account(&ctx, "audit-service", true).await.unwrap_err(), "delete_service_account");
}

#[tokio::test]
async fn a_read_the_store_refuses_stops_the_policy_lookup_it_needs_first() {
    let (iam, records) = iam_with_an_outage_store().await;
    let ctx = Ctx::background();
    assert_eq!(iam.current_policies("read-reports").await.unwrap(), "");

    records.refusing_reads.store(true, Ordering::Relaxed);
    assert_refused_read(iam.current_policies("read-reports").await.unwrap_err(), "current_policies");
    let error = iam.new_service_account(&ctx, "report-reader", Vec::new(), service_account_opts()).await.unwrap_err();
    assert_refused_read(error, "new_service_account");
}

#[tokio::test]
async fn a_service_account_may_not_expire_before_the_minimum_lifetime() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    iam.create_user(&ctx, "report-reader", user_request("unit-report-reader-key")).await.unwrap();
    let expired = NewServiceAccountOpts { expiration: Some(Timestamp::now()), ..service_account_opts() };
    let error = iam.new_service_account(&ctx, "report-reader", Vec::new(), expired).await.unwrap_err();
    assert_eq!(error.to_string(), "invalid service account expiration", "the too short lifetime is refused by name");
    assert!(iam.list_service_accounts(&ctx, "report-reader").await.unwrap().is_empty());
}

#[tokio::test]
async fn an_entity_query_stops_when_the_config_never_finishes_loading() {
    let (client, _) = outage_client();
    let iam = iam_before_first_load(client, SRV_USERS_SYS_TYPE.get());
    iam.ldap_config.write().ldap.enabled = true;
    let ctx = Ctx::background();
    ctx.cancel();

    let error = iam.query_policy_entities(&ctx, admin_types::PolicyEntitiesQuery::default()).await.unwrap_err();
    assert!(matches!(error.downcast_ref::<s3lite_ctx::CtxError>(), Some(s3lite_ctx::CtxError::Canceled)), "the cancelled context is the reason: {error:#}");
    let error = iam.query_ldap_policy_entities(&ctx, admin_types::PolicyEntitiesQuery::default()).await.unwrap_err();
    assert!(matches!(error.downcast_ref::<s3lite_ctx::CtxError>(), Some(s3lite_ctx::CtxError::Canceled)), "the cancelled context is the reason: {error:#}");
}

#[tokio::test]
async fn a_policy_may_not_be_attached_to_a_temporary_session() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    add_reader(&iam, &ctx).await;
    let session = signed_temporary_key("report-reader", serde_json::Map::new());
    iam.set_temp_user(&ctx, &session.access_key, session.clone(), "").await.unwrap();

    let request = admin_types::PolicyAssociationReq { user: session.access_key.clone(), policies: vec!["read-reports".into()], ..Default::default() };
    let error = iam.policy_db_update_builtin(&ctx, true, request).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::IAMActionNotAllowed), "a temporary session never receives a mapped policy: {error}");
}
#[tokio::test]
async fn a_builtin_policy_check_reports_the_read_the_store_refused() {
    let (iam, records) = iam_with_an_outage_store().await;
    let ctx = Ctx::background();

    records.refusing_reads.store(true, Ordering::Relaxed);
    let error = iam.delete_policy(&ctx, "readonly", true).await.unwrap_err();

    assert_refused_read(error, "delete_policy of a built-in policy");
}
