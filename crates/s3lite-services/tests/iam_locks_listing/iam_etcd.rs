//! IAM over an etcd: the records live below the namespace of the client, a second server over the same etcd sees the
//! changes of the first through the watch, and a failing etcd fails the calls without breaking the cache.
use crate::common::{READ_DATA_POLICY, WRITE_DATA_POLICY, ctx, get_object, policy_of, text, user_request};
use crate::memory_etcd::MemoryEtcd;
use crate::server::TestServer;
use s3lite_services::admin_types::{ACCOUNT_DISABLED, PolicyAssociationReq};
use s3lite_services::cmd::*;
use std::time::Duration;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| name.to_string()).collect()
}

fn user_key(name: &str) -> MappedPolicyKey<'_> {
    MappedPolicyKey { name, user_type: REG_USER, is_group: false }
}

/// Polls until `condition` holds (the watch delivers asynchronously).
async fn eventually<F, Fut>(what: &str, condition: F)
where
    F: Fn() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    for _ in 0..200 {
        if condition().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{what} did not happen within ten seconds");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn iam_records_live_in_the_etcd_below_the_namespace_of_the_client() {
    let etcd = MemoryEtcd::new();
    let server = TestServer::start_over_etcd("etcd-keys", &etcd).await;
    let iam = server.iam();
    let ctx = ctx();

    iam.set_policy(&ctx, "read-data", policy_of(READ_DATA_POLICY)).await.unwrap();
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    iam.add_users_to_group(&ctx, "devs", names(&["alice"])).await.unwrap();
    iam.policy_db_set(&ctx, user_key("alice"), "read-data").await.unwrap();
    iam.new_service_account(&ctx, "alice", Vec::new(), NewServiceAccountOpts { access_key: "svcacct1".into(), secret_key: "svcacct1-secret".into(), ..Default::default() }).await.unwrap();

    let keys = etcd.keys("s3lite/config/iam/");
    for expected in ["policies/read-data/policy.json", "users/alice/identity.json", "groups/devs/members.json", "policydb/users/alice.json", "service-accounts/svcacct1/identity.json", "format.json"] {
        assert!(keys.contains(&format!("s3lite/config/iam/{expected}")), "{expected} is stored: {keys:?}");
    }
    assert!(iam.check_key(&ctx, "alice").await.unwrap().1);
    iam.delete_user(&ctx, "alice", true).await.unwrap();
    assert!(!iam.get_user(&ctx, "alice").await.1);
    assert!(iam.get_user(&ctx, "svcacct1").await.0.credentials.access_key.is_empty(), "the service account went with its parent");
}

/// A server that stored two users, a group, a policy and their mappings in an etcd, and a second server started over it.
async fn two_servers_over_one_etcd() -> (MemoryEtcd, TestServer, TestServer) {
    let etcd = MemoryEtcd::new();
    let first = TestServer::start_over_etcd("etcd-first", &etcd).await;
    let ctx = ctx();
    first.iam().set_policy(&ctx, "read-data", policy_of(READ_DATA_POLICY)).await.unwrap();
    first.iam().create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    first.iam().create_user(&ctx, "bob", user_request("bob-secret-key")).await.unwrap();
    first.iam().add_users_to_group(&ctx, "devs", names(&["alice", "bob"])).await.unwrap();
    first.iam().policy_db_set(&ctx, user_key("alice"), "read-data").await.unwrap();
    first.iam().policy_db_set(&ctx, MappedPolicyKey { name: "devs", user_type: REG_USER, is_group: true }, "read-data").await.unwrap();

    let second = TestServer::start_over_etcd("etcd-second", &etcd).await;
    (etcd, first, second)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_server_over_the_same_etcd_loads_what_the_first_stored_and_follows_its_changes() {
    let (_etcd, first, second) = two_servers_over_one_etcd().await;
    let ctx = ctx();
    let iam = second.iam();
    assert!(iam.get_user(&ctx, "alice").await.1, "loaded at start");
    assert_eq!(iam.get_group_description("devs").await.unwrap().members, names(&["alice", "bob"]));
    assert!(iam.is_allowed(get_object("alice", "data", "x")).await);

    // changes of the first server arrive through the watch
    first.iam().create_user(&ctx, "carol", user_request("carol-secret-key")).await.unwrap();
    eventually("the new user reaches the second server", || async { iam.get_user(&ctx, "carol").await.1 }).await;
    first.iam().set_policy(&ctx, "write-data", policy_of(WRITE_DATA_POLICY)).await.unwrap();
    eventually("the new policy reaches the second server", || async { iam.info_policy("write-data").is_ok() }).await;
    first.iam().policy_db_update_builtin(&ctx, true, PolicyAssociationReq { user: "carol".into(), policies: names(&["write-data"]), ..Default::default() }).await.unwrap();
    eventually("the policy mapping reaches the second server", || async { iam.policy_db_get("carol", &[]).await.map(|policies| policies == names(&["write-data"])).unwrap_or(false) }).await;
    first.iam().set_user_status(&ctx, "bob", ACCOUNT_DISABLED).await.unwrap();
    eventually("the status reaches the second server", || async { !iam.get_user(&ctx, "bob").await.1 }).await;
    first.iam().remove_users_from_group(&ctx, "devs", names(&["bob"])).await.1.unwrap();
    eventually("the group change reaches the second server", || async { iam.get_group_description("devs").await.map(|group| group.members == names(&["alice"])).unwrap_or(false) }).await;
    first.iam().delete_policy(&ctx, "write-data", true).await.unwrap_err();
    first.iam().policy_db_set(&ctx, user_key("carol"), "").await.unwrap();
    first.iam().delete_policy(&ctx, "write-data", true).await.unwrap();
    eventually("the policy deletion reaches the second server", || async { iam.info_policy("write-data").is_err() }).await;
    first.iam().delete_user(&ctx, "carol", true).await.unwrap();
    eventually("the user deletion reaches the second server", || async { !iam.get_user(&ctx, "carol").await.1 }).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_temporary_credentials_and_service_accounts_of_the_first_server_reach_the_second() {
    let (_etcd, first, second) = two_servers_over_one_etcd().await;
    let ctx = ctx();
    let iam = second.iam();
    let temporary = crate::iam_accounts::temporary_credentials("alice", &[]);
    first.iam().set_temp_user(&ctx, &temporary.access_key, temporary.clone(), "").await.unwrap();
    eventually("the temporary credential reaches the second server", || async { iam.get_user(&ctx, &temporary.access_key).await.1 }).await;
    first.iam().revoke_tokens(&ctx, "alice", "").await.unwrap();
    eventually("the revocation reaches the second server", || async { !iam.get_user(&ctx, &temporary.access_key).await.1 }).await;

    let (account, _) = first.iam().new_service_account(&ctx, "alice", Vec::new(), NewServiceAccountOpts::default()).await.unwrap();
    eventually("the service account reaches the second server", || async { iam.get_user(&ctx, &account.access_key).await.1 }).await;
    first.iam().delete_service_account(&ctx, &account.access_key, true).await.unwrap();
    eventually("the service account deletion reaches the second server", || async { !iam.get_user(&ctx, &account.access_key).await.1 }).await;
}

const FOREIGN_USER: &[u8] = br#"{"version":1,"credentials":{"accessKey":"erin","secretKey":"erin-secret-key","status":"on"},"updatedAt":"2026-01-01T00:00:00Z"}"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_watch_that_cannot_start_is_started_again() {
    let etcd = MemoryEtcd::new();
    etcd.refuse_next_watch();
    let server = TestServer::start_over_etcd("etcd-refused", &etcd).await;
    let iam = server.iam();
    eventually("the watch starts after the refusal", || async { etcd.watches_started() >= 1 }).await;
    etcd.write("s3lite/config/iam/users/erin/identity.json", FOREIGN_USER);
    eventually("the foreign write is delivered", || async { iam.get_user(&ctx(), "erin").await.1 }).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_watch_that_ends_is_started_again() {
    let etcd = MemoryEtcd::new();
    etcd.end_next_watch();
    let server = TestServer::start_over_etcd("etcd-ended", &etcd).await;
    let iam = server.iam();
    eventually("a second watch starts after the first ended", || async { etcd.watches_started() >= 2 }).await;
    etcd.write("s3lite/config/iam/users/erin/identity.json", FOREIGN_USER);
    eventually("the foreign write is delivered", || async { iam.get_user(&ctx(), "erin").await.1 }).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failing_etcd_fails_the_calls_and_the_cache_stays_usable() {
    let etcd = MemoryEtcd::new();
    let server = TestServer::start_over_etcd("etcd-down", &etcd).await;
    let iam = server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();

    etcd.fail_with("etcdserver: no leader");
    assert!(text(iam.create_user(&ctx, "bob", user_request("bob-secret-key")).await).contains("no leader"));
    assert!(iam.set_policy(&ctx, "read-data", policy_of(READ_DATA_POLICY)).await.is_err());
    assert!(iam.load(&ctx, false).await.is_err(), "the refresh fails and keeps the cache");
    assert!(iam.check_key(&ctx, "alice").await.unwrap().1, "the cached user still authenticates");
    assert!(iam.list_policies(&ctx, "").await.is_err());
    etcd.recover();
    iam.create_user(&ctx, "bob", user_request("bob-secret-key")).await.unwrap();
    iam.load(&ctx, false).await.unwrap();
    assert!(iam.get_user(&ctx, "bob").await.1);
}

const EXPIRED_USER: &[u8] = br#"{"version":1,"credentials":{"accessKey":"gone","secretKey":"gone-secret-key","expiration":"2020-01-01T00:00:00Z","status":"on"},"updatedAt":"2020-01-01T00:00:00Z"}"#;
const TOMBSTONE: &[u8] = br#"{"version":1,"deleted":true}"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn records_in_the_etcd_that_are_damaged_stop_the_load_except_a_temporary_credential_and_the_ones_that_are_gone_are_skipped() {
    let etcd = MemoryEtcd::new();
    let server = TestServer::start_over_etcd("etcd-damage", &etcd).await;
    let iam = server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();

    for (path, damaged) in [
        ("users/zed/identity.json", "users"),
        ("groups/broken/members.json", "group"),
        ("policies/broken/policy.json", "policy"),
        ("policydb/users/zed.json", "mapping"),
        ("service-accounts/svcbroken/identity.json", "service account"),
    ] {
        let key = format!("s3lite/config/iam/{path}");
        etcd.write(&key, b"{not json");
        assert!(iam.load(&ctx, false).await.is_err(), "a damaged {damaged} record stops the load");
        etcd.write(&key, if path.starts_with("service-accounts") { EXPIRED_USER } else { TOMBSTONE });
        iam.load(&ctx, false).await.unwrap_or_else(|error| panic!("{damaged} tombstoned: {error:#}"));
    }
    etcd.write("s3lite/config/iam/users/gone/identity.json", EXPIRED_USER);
    etcd.write("s3lite/config/iam/sts/stsbroken/identity.json", b"{not json");
    iam.load(&ctx, false).await.expect("a damaged temporary credential is skipped and logged, the load goes on");
    assert!(iam.get_user(&ctx, "alice").await.1 && !iam.get_user(&ctx, "stsbroken").await.1);
    etcd.write("s3lite/config/iam/sts/stsbroken/identity.json", TOMBSTONE);
    etcd.write("s3lite/config/iam/policydb/sts-users/ghost.json", br#"{"version":1,"policy":"readonly"}"#);
    iam.load(&ctx, false).await.unwrap();
    assert!(!iam.get_user(&ctx, "gone").await.1, "an expired user is skipped");
    assert!(iam.get_user(&ctx, "alice").await.1);
    assert!(iam.list_groups(&ctx).await.unwrap().is_empty());
    assert!(iam.list_policies(&ctx, "").await.is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_built_in_policy_is_deleted_over_an_etcd() {
    let etcd = MemoryEtcd::new();
    let server = TestServer::start_over_etcd("etcd-builtin", &etcd).await;
    let iam = server.iam();
    iam.delete_policy(&ctx(), "readonly", false).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_built_in_policy_cannot_be_deleted_from_an_etcd_either_until_it_is_stored_under_its_name() {
    let etcd = MemoryEtcd::new();
    let server = TestServer::start_over_etcd("etcd-builtin-policy", &etcd).await;
    let iam = server.iam();
    let ctx = ctx();

    assert!(text(iam.delete_policy(&ctx, "readonly", true).await).contains("not allowed to be deleted"));

    iam.set_policy(&ctx, "readonly", policy_of(READ_DATA_POLICY)).await.unwrap();
    etcd.fail_with("etcdserver: no leader");
    assert!(!text(iam.delete_policy(&ctx, "readonly", true).await).contains("not allowed to be deleted"), "a storage that fails says so");
    etcd.recover();
    iam.delete_policy(&ctx, "readonly", true).await.expect("the stored policy of that name goes");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_etcd_that_refuses_a_part_of_what_the_store_asks_for_fails_that_call_and_no_other() {
    let etcd = MemoryEtcd::new();
    let server = TestServer::start_over_etcd("etcd-parts", &etcd).await;
    let iam = server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    iam.add_users_to_group(&ctx, "devs", names(&["alice"])).await.unwrap();

    etcd.fail_writes_below("s3lite/config/iam/users/", "etcdserver: request timed out");
    assert!(iam.create_user(&ctx, "bob", user_request("bob-secret-key")).await.is_err(), "the record cannot be written");
    assert!(iam.delete_user(&ctx, "alice", false).await.is_err(), "nor deleted");
    etcd.recover();

    for prefix in ["s3lite/config/iam/users/", "s3lite/config/iam/groups/", "s3lite/config/iam/policydb/sts-users/", "s3lite/config/iam/policies/"] {
        etcd.fail_reads_below(prefix, "etcdserver: request timed out");
        assert!(iam.load(&ctx, false).await.is_err(), "{prefix}");
        etcd.recover();
    }
    iam.load(&ctx, false).await.unwrap();

    etcd.write("s3lite/config/iam/policies/broken/policy.json", b"this is no policy");
    assert!(iam.load(&ctx, false).await.is_err(), "a policy that cannot be parsed stops the load");
    assert!(iam.load_policy(&ctx, "broken").await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_record_that_the_key_of_the_cluster_cannot_open_is_an_error_and_not_a_missing_record() {
    let etcd = MemoryEtcd::new();
    let server = TestServer::start_with("etcd-sealed", crate::server::Setup { pools: 1, etcd: Some(etcd.client("s3lite/")), kms: true, ..Default::default() }).await;
    let iam = server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    iam.set_policy(&ctx, "read-data", policy_of(READ_DATA_POLICY)).await.unwrap();

    etcd.write("s3lite/config/iam/users/alice/identity.json", b"sealed with another key");
    etcd.write("s3lite/config/iam/policies/read-data/policy.json", b"sealed with another key");

    assert!(iam.load_user_by_access_key(&ctx, "alice", REG_USER).await.is_err());
    assert!(iam.load_policy(&ctx, "read-data").await.is_err());
    assert!(iam.load(&ctx, false).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_watch_whose_stream_fails_is_started_again() {
    let etcd = MemoryEtcd::new();
    etcd.fail_next_watch_stream();
    let server = TestServer::start_over_etcd("etcd-stream-fails", &etcd).await;
    let iam = server.iam();
    eventually("a second watch starts after the stream failed", || async { etcd.watches_started() >= 2 }).await;
    etcd.write("s3lite/config/iam/users/erin/identity.json", FOREIGN_USER);
    eventually("the foreign write is delivered", || async { iam.get_user(&ctx(), "erin").await.1 }).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_watch_whose_receiver_is_gone_ends_and_a_new_one_is_started() {
    let etcd = MemoryEtcd::new();
    let server = TestServer::start_over_etcd("etcd-receiver-gone", &etcd).await;
    let watcher = server.iam().store().iam_storage_api.clone().as_watcher().expect("the etcd store watches");
    let started = etcd.watches_started();
    let watch_ctx = ctx();
    let events = watcher.watch(&watch_ctx, "config/iam/");
    eventually("the watch of the test starts", || async { etcd.watches_started() > started }).await;
    drop(events);
    etcd.write("s3lite/config/iam/users/frank/identity.json", FOREIGN_USER);
    eventually("the watch whose receiver is gone starts again", || async { etcd.watches_started() > started + 1 }).await;
    watch_ctx.cancel();
}
