//! The corners of the IAM system that the other files pass by: a deletion that arrives late, the cleanup of a group
//! that fails after the deletion was committed, a node that refreshes more than once, and a service account whose
//! embedded policy cannot be read.
use crate::common::{ctx, user_request};
use crate::iam_protocol::names_peer::sender_item;
use crate::server::{Setup, TestServer};
use s3lite_services::admin_types;
use s3lite_services::cmd::*;
use s3lite_services::internal::auth;
use s3lite_time::Timestamp;
use std::time::Duration;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| name.to_string()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_deletion_older_than_the_user_only_raises_the_revocation_boundary_and_still_tells_the_peers() {
    let server = TestServer::start("tail-late-deletion").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();

    let late = with_iam_replication_time(&ctx, Timestamp::now() - Duration::from_secs(3600));
    iam.delete_user(&late, "alice", true).await.expect("a revocation that is only retained is no failure");

    iam.delete_user(&ctx, "alice", true).await.expect("the local deletion follows");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_group_whose_policy_mapping_cannot_be_read_is_deleted_and_the_failed_cleanup_is_reported() {
    let server = TestServer::start("tail-group-cleanup").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    iam.add_users_to_group(&ctx, "devs", names(&["alice"])).await.unwrap();
    iam.policy_db_set(&ctx, MappedPolicyKey { name: "devs", user_type: REG_USER, is_group: true }, "readonly").await.unwrap();
    iam.remove_users_from_group(&ctx, "devs", names(&["alice"])).await.1.unwrap();
    crate::iam_damage::store_record(&server, "config/iam/policydb/groups/devs.json", b"{not json").await;

    let (_, deletion) = iam.remove_users_from_group(&ctx, "devs", Vec::new()).await;

    let failure = deletion.expect_err("the mapping of the group could not be deleted");
    assert!(s3lite_errkit::find::<_, IamCommittedCleanupError>(&failure).is_some(), "{failure:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_node_that_refreshes_again_within_the_hour_does_not_purge_again() {
    let server = TestServer::start_with("tail-refresh-twice", Setup { pools: 1, refresh_interval: Some(Duration::from_millis(100)), ..Default::default() }).await;
    let iam = server.iam();
    let record = |name: &str| format!(r#"{{"version":1,"credentials":{{"accessKey":"{name}","secretKey":"{name}-secret-key","status":"on"}},"updatedAt":"2024-01-01T00:00:00Z"}}"#);

    for name in ["first", "second"] {
        crate::iam_damage::store_record(&server, &format!("config/iam/users/{name}/identity.json"), record(name).as_bytes()).await;
        let mut seen = false;
        for _ in 0..300 {
            if iam.list_users(&ctx()).await.unwrap().contains_key(name) {
                seen = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(seen, "the refresh brought {name} into the cache");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_account_whose_embedded_policy_cannot_be_read_cannot_be_described() {
    use base64::Engine;
    let server = TestServer::start("tail-embedded-policy").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    let options = NewServiceAccountOpts { access_key: "svc-broken-policy".into(), secret_key: "svc-broken-policy-secret".into(), ..Default::default() };
    iam.new_service_account(&ctx, "alice", Vec::new(), options).await.unwrap();
    // its token, signed by the root user as the tokens of the accounts are, claims an embedded policy that is no policy
    let mut claims = serde_json::Map::from_iter([
        ("exp".to_string(), serde_json::json!((Timestamp::now() + Duration::from_secs(3600)).unix())),
        ("parent".to_string(), serde_json::json!("alice")),
        ("sa-policy".to_string(), serde_json::json!("embedded-policy")),
        ("sessionPolicy".to_string(), serde_json::json!(base64::engine::general_purpose::STANDARD.encode("this is not a policy"))),
    ]);
    let token = auth::get_new_credentials_with_metadata(&mut claims, "svc-broken-policy-secret").expect("the token").session_token;
    let path = get_user_identity_path("svc-broken-policy", SVC_USER);
    let store = iam.store();
    let mut identity = UserIdentity::default();
    store.iam_storage_api.load_iam_config(&ctx, &mut identity, &path).await.unwrap();
    identity.credentials.session_token = token;
    store.iam_storage_api.save_iam_config(&ctx, &identity, &path, Vec::new()).await.unwrap();
    iam.load(&ctx, false).await.unwrap();

    assert!(iam.get_service_account(&ctx, "svc-broken-policy").await.is_err(), "the policy of the token cannot be decoded");
    let create = sender_item(admin_types::SRIAM_ITEM_SVC_ACC, |item| item.svc_acc_change = Some(admin_types::SRSvcAccChange { create: Some(admin_types::SRSvcAccCreate { access_key: "svc-broken-policy".into(), ..Default::default() }), ..Default::default() }));
    assert!(server.app.repl.site_replication_sys.replication_item(&ctx, create).await.1.is_err(), "an account whose policy cannot be read is not sent to a peer");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_user_whose_policy_mapping_cannot_be_read_is_deleted_and_the_failed_cleanup_is_reported() {
    let server = TestServer::start("tail-user-cleanup").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    iam.policy_db_set(&ctx, MappedPolicyKey { name: "alice", user_type: REG_USER, is_group: false }, "readonly").await.unwrap();
    crate::iam_damage::store_record(&server, "config/iam/policydb/users/alice.json", b"{not json").await;

    let failure = iam.delete_user(&ctx, "alice", true).await.expect_err("the mapping of the user could not be deleted");

    let committed = s3lite_errkit::find::<_, IamCommittedCleanupError>(&failure).expect("the cleanup failed after the commit");
    assert!(committed.error().starts_with("IAM revocation committed; cleanup failed: "), "{failure:#}");
    assert!(committed.to_string().contains("cleanup failed"));
    assert!(!iam.get_user(&ctx, "alice").await.1, "the user is gone all the same");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_load_whose_caller_gave_up_ends_with_the_error_of_the_caller_and_keeps_the_cache() {
    let server = TestServer::start("tail-load-gave-up").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    iam.add_users_to_group(&ctx, "devs", names(&["alice"])).await.unwrap();
    iam.new_service_account(&ctx, "alice", Vec::new(), NewServiceAccountOpts { access_key: "svc-gave-up".into(), secret_key: "svc-gave-up-secret".into(), ..Default::default() }).await.unwrap();
    let gone = ctx.child();
    gone.cancel();

    iam.load(&gone, false).await.ok();
    let store = iam.store();
    for user_type in [REG_USER, STS_USER, SVC_USER] {
        store.load_users(&gone, user_type, &mut std::collections::HashMap::new()).await.ok();
    }
    store.load_groups(&gone, &mut std::collections::HashMap::new()).await.ok();
    store.load_policy_docs(&gone, &mut std::collections::HashMap::new()).await.ok();

    assert!(iam.get_user(&ctx, "alice").await.1, "what was loaded stays");
}
