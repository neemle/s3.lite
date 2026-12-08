use super::test_support::{iam_before_first_load, local_iam, memory_client_with_watch};
use crate::iam_sys::{LDAP_USERS_SYS_TYPE, SRV_USERS_SYS_TYPE};
use crate::internal::auth;
use crate::{MappedPolicyKey, NewServiceAccountOpts, PeerError, REG_USER, UpdateServiceAccountOpts, admin_types};
use anyhow::Error;
use s3lite_ctx::Ctx;

fn failed(label: &str, error: Option<Error>) -> Error {
    error.unwrap_or_else(|| panic!("{label} returned Ok although it cannot answer without the store"))
}

// Until the store is attached, no call may answer from the empty cache: an identity is not absent
// and a policy is not deleted, the service simply is not initialized. This is what the peer
// notification handlers and every administration entry point have to report.
#[tokio::test]
async fn every_store_backed_call_answers_that_iam_is_not_initialized() {
    let iam = local_iam();
    let ctx = Ctx::background();
    let assignment = admin_types::PolicyAssociationReq {
        user: "report-reader".into(), policies: vec!["read-reports".into()], ..Default::default()
    };
    let mapping = MappedPolicyKey { name: "report-reader", user_type: REG_USER, is_group: false };
    let session = auth::create_credentials("session-key", "session-secret").unwrap();

    let errors = [
        failed("query_ldap_policy_entities", iam.query_ldap_policy_entities(&ctx, admin_types::PolicyEntitiesQuery::default()).await.err()),
        failed("query_policy_entities", iam.query_policy_entities(&ctx, admin_types::PolicyEntitiesQuery::default()).await.err()),
        failed("is_temp_user", iam.is_temp_user("report-reader").err()),
        failed("identity_record", iam.identity_record("report-reader").err()),
        failed("get_user_info", iam.get_user_info(&ctx, "report-reader").await.err()),
        failed("set_user_status", iam.set_user_status(&ctx, "report-reader", admin_types::ACCOUNT_ENABLED).await.err()),
        failed("new_service_account", iam.new_service_account(&ctx, "report-reader", Vec::new(), NewServiceAccountOpts::default()).await.err()),
        failed("update_service_account", iam.update_service_account(&ctx, "report-service", UpdateServiceAccountOpts::default()).await.err()),
        failed("list_service_accounts", iam.list_service_accounts(&ctx, "report-reader").await.err()),
        failed("list_sts_accounts", iam.list_sts_accounts(&ctx, "report-reader").await.err()),
        failed("list_all_access_keys", iam.list_all_access_keys(&ctx).await.err()),
        failed("get_service_account_identity", iam.get_service_account_identity(&ctx, "report-service").await.err()),
        failed("get_temporary_account", iam.get_temporary_account(&ctx, "session-key").await.err()),
        failed("delete_service_account", iam.delete_service_account(&ctx, "report-service", false).await.err()),
        failed("create_user", iam.create_user(&ctx, "report-reader", admin_types::AddOrUpdateUserReq::default()).await.err()),
        failed("add_users_to_group", iam.add_users_to_group(&ctx, "report-team", vec!["report-reader".into()]).await.err()),
        failed("set_group_status", iam.set_group_status(&ctx, "report-team", true).await.err()),
        failed("get_group_description", iam.get_group_description("report-team").await.err()),
        failed("list_groups", iam.list_groups(&ctx).await.err()),
        failed("policy_db_set", iam.policy_db_set(&ctx, mapping, "read-reports").await.err()),
        failed("policy_db_update_builtin", iam.policy_db_update_builtin(&ctx, true, assignment.clone()).await.err()),
        failed("policy_db_update_ldap", iam.policy_db_update_ldap(&ctx, true, assignment).await.err()),
        failed("policy_db_get", iam.policy_db_get("report-reader", &[]).await.err()),
        failed("delete_policy", iam.delete_policy(&ctx, "read-reports", true).await.err()),
        failed("set_temp_user", iam.set_temp_user(&ctx, "session-key", session, "read-reports").await.err()),
        failed("list_bucket_users", iam.list_bucket_users(&ctx, "reports").await.err()),
        failed("list_users", iam.list_users(&ctx).await.err()),
        failed("load_group", iam.load_group(&ctx, "report-team").await.err()),
        failed("load_policy", iam.load_policy(&ctx, "read-reports").await.err()),
        failed("load_policy_mapping", iam.load_policy_mapping(&ctx, "report-reader", REG_USER, false).await.err()),
        failed("load_user_by_access_key", iam.load_user_by_access_key(&ctx, "report-reader", REG_USER).await.err()),
        failed("load_user_after_delete", iam.load_user_after_delete(&ctx, "report-reader").await.err()),
    ];
    for error in errors {
        assert!(s3lite_errkit::has(&error, &PeerError::ServerNotInitialized), "{error:#}");
    }
}

// A listing call waits for the first cache load instead of answering with an empty map. The
// request context that ends first is the error, so a client that gave up is reported as such.
#[tokio::test]
async fn listing_reports_a_cancelled_request_while_the_first_load_is_pending() {
    let canceled = Ctx::background().child();
    canceled.cancel();

    let (client, _watch, _released) = memory_client_with_watch();
    let iam = iam_before_first_load(client, SRV_USERS_SYS_TYPE.get());
    let errors = [
        failed("list_groups", iam.list_groups(&canceled).await.err()),
        failed("list_service_accounts", iam.list_service_accounts(&canceled, "report-reader").await.err()),
        failed("list_sts_accounts", iam.list_sts_accounts(&canceled, "report-reader").await.err()),
        failed("list_all_access_keys", iam.list_all_access_keys(&canceled).await.err()),
        failed("list_bucket_users", iam.list_bucket_users(&canceled, "reports").await.err()),
    ];
    for error in errors {
        assert_eq!(error.downcast_ref::<s3lite_ctx::CtxError>(), Some(&s3lite_ctx::CtxError::Canceled), "{error:#}");
    }

    let (client, _watch, _released) = memory_client_with_watch();
    let directory = iam_before_first_load(client, LDAP_USERS_SYS_TYPE);
    let error = failed("list_ldap_users", directory.list_ldap_users(&canceled).await.err());
    assert_eq!(error.downcast_ref::<s3lite_ctx::CtxError>(), Some(&s3lite_ctx::CtxError::Canceled), "{error:#}");
}
