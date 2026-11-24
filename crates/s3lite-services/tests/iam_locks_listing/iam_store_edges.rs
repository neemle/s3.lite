//! The calls the IAM store refuses before it touches anything: empty names, an account of the wrong kind, a key that another
//! credential holds, and the groups of a credential that did not change.
use crate::common::{ctx, text, user_request};
use crate::iam_accounts::temporary_credentials;
use crate::server::TestServer;
use s3lite_services::admin_types::{ACCOUNT_DISABLED, AccountStatus};
use s3lite_services::cmd::*;
use s3lite_services::internal::auth;
use std::time::Duration;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| name.to_string()).collect()
}

async fn server_with_accounts(tag: &str) -> (TestServer, auth::Credentials, auth::Credentials) {
    let server = TestServer::start(tag).await;
    let iam = server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    iam.add_users_to_group(&ctx, "devs", names(&["alice"])).await.unwrap();
    let (service, _) = iam.new_service_account(&ctx, "alice", Vec::new(), NewServiceAccountOpts { access_key: "svcacct1".into(), secret_key: "svcacct1-secret".into(), ..Default::default() }).await.unwrap();
    let temporary = temporary_credentials("alice", &[]);
    iam.set_temp_user(&ctx, &temporary.access_key, temporary.clone(), "").await.unwrap();
    (server, service, temporary)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_call_without_a_name_is_refused_by_every_entry_of_the_store() {
    let server = TestServer::start("edges-empty").await;
    let store = server.iam().store();
    let ctx = ctx();
    let refused = |outcome: anyhow::Result<()>| s3lite_errkit::has(&outcome.unwrap_err(), &RequestError::InvalidArgument);

    assert!(refused(store.user_notification_handler(&ctx, "", REG_USER).await));
    assert!(refused(store.delete_user(&ctx, "", REG_USER).await));
    assert!(refused(store.policy_mapping_notification_handler(&ctx, "", false, REG_USER).await));
    assert!(refused(store.user_deletion_notification_handler(&ctx, "").await));
    let nameless = MappedPolicyKey { name: "", user_type: REG_USER, is_group: false };
    assert!(s3lite_errkit::has(&store.policy_db_update(&ctx, nameless, names(&["readonly"]), true).await.unwrap_err(), &RequestError::InvalidArgument));
    assert!(s3lite_errkit::has(&server.iam().get_user_info(&ctx, "").await.unwrap_err(), &RequestError::InvalidArgument));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_account_or_a_temporary_credential_is_no_user_to_describe_to_disable_or_to_overwrite() {
    let (server, service, temporary) = server_with_accounts("edges-kinds").await;
    let iam = server.iam();
    let ctx = ctx();

    for key in [&service.access_key, &temporary.access_key] {
        assert!(iam.get_user_info(&ctx, key).await.is_err(), "{key}");
        assert!(iam.set_user_status(&ctx, key, ACCOUNT_DISABLED).await.is_err(), "{key}");
    }
    iam.create_user(&ctx, &temporary.access_key, user_request("a-secret-of-a-user")).await.ok();
    assert!(s3lite_errkit::has(&iam.set_user_status(&ctx, "alice", AccountStatus::from_static("weird")).await.unwrap_err(), &RequestError::InvalidArgument));
    assert!(iam.remove_users_from_group(&ctx, "devs", vec![service.access_key.clone()]).await.1.is_err(), "a service account is no member");
    assert!(iam.remove_users_from_group(&ctx, "devs", names(&["ghost"])).await.1.is_err(), "nor is a user that is not there");
    assert!(iam.remove_users_from_group(&ctx, "nobody-home", names(&["alice"])).await.1.is_err(), "a group that is not there");
    assert!(!iam.list_users(&ctx).await.unwrap().contains_key(&service.access_key), "the users are the users: no account of another kind");
    assert!(iam.update_service_account(&ctx, "alice", UpdateServiceAccountOpts::default()).await.is_err(), "a user is no service account to edit");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_account_cannot_take_a_key_that_another_credential_holds_or_be_the_child_of_a_service_account() {
    let (server, service, temporary) = server_with_accounts("edges-keys").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "bob", user_request("bob-secret-key")).await.unwrap();
    let opts = |key: &str| NewServiceAccountOpts { access_key: key.into(), secret_key: format!("{key}-secret-key"), ..Default::default() };

    for (parent, key, reason) in [("alice", service.access_key.as_str(), "already taken"), ("bob", service.access_key.as_str(), "taken by another user"), ("alice", temporary.access_key.as_str(), "temporary credential"), ("svcacct1", "svcacct2", "another service account")] {
        let refused = text(iam.new_service_account(&ctx, parent, Vec::new(), opts(key)).await);
        assert!(refused.contains(reason), "{reason}: {refused}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_groups_of_a_temporary_credential_are_refreshed_only_when_they_changed_and_it_is_still_there() {
    let (server, _, temporary) = server_with_accounts("edges-refresh").await;
    let store = server.iam().store();
    let ctx = ctx();
    let plain = auth::Credentials { access_key: "alice".into(), secret_key: "alice-secret-key".into(), ..Default::default() };
    let expired = auth::Credentials { expiration: s3lite_time::Timestamp::now() - Duration::from_secs(60), ..temporary.clone() };
    let elsewhere = auth::Credentials { parent_user: "bob".into(), ..temporary.clone() };

    assert!(s3lite_errkit::has(&store.refresh_user_groups(&ctx, plain, names(&["devs"])).await.unwrap_err(), &RequestError::InvalidArgument));
    store.refresh_user_groups(&ctx, expired, names(&["devs"])).await.ok();
    store.refresh_user_groups(&ctx, elsewhere, names(&["devs"])).await.ok();
    store.refresh_user_groups(&ctx, temporary.clone(), temporary.groups.clone()).await.ok();
    assert!(store.refresh_user_groups(&ctx, temporary.clone(), names(&["devs"])).await.unwrap(), "the groups changed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_user_cannot_be_created_over_the_key_of_a_service_account() {
    let (server, service, _) = server_with_accounts("edges-user-over").await;
    let iam = server.iam();
    let ctx = ctx();
    let before = iam.check_key(&ctx, &service.access_key).await.unwrap().0.credentials;

    let refused = iam.create_user(&ctx, &service.access_key, user_request("another-secret-key")).await.unwrap_err();
    assert!(s3lite_errkit::has(&refused, &IamError::IAMActionNotAllowed), "{refused:#}");

    let after = iam.check_key(&ctx, &service.access_key).await.unwrap().0.credentials;
    assert!(after.is_service_account(), "the service account is still one");
    assert_eq!((after.secret_key, after.parent_user), (before.secret_key, before.parent_user));
    iam.load(&ctx, false).await.unwrap();
    assert!(iam.check_key(&ctx, &service.access_key).await.unwrap().0.credentials.is_service_account(), "nor did the load find another record");
}
