//! What the IAM store does with records that are damaged, expired, tombstoned or named in a way the drives cannot store, and
//! with an object layer that is not there yet.
use crate::common::{READ_DATA_POLICY, ctx, policy_of, text, user_request};
use crate::server::TestServer;
use s3lite_erasure::env::EngineHost;
use s3lite_iam::{IAMStoreSys, IamStoreSlots, new_iam_object_store, new_iam_sys_with};
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::hubs::iam::{
    CredentialLookup, GroupAdministration, IamPeerReload, PolicyAdministration, PolicyAssignment,
    ServiceAccountAdministration, UserAdministration,
};
use s3lite_ports::ports::iam::{IAMStorageAPI, MappedPolicyKey};
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{AuthCtx, ObjectIO, auth, iam};
use s3lite_service_core::cmd::hub_ports::{IamAccountPeerBroadcast, IamPeerBroadcast};
use s3lite_service_core::cmd::request_auth_types::account;
use s3lite_types::reloc::iam::{NewServiceAccountOpts, REG_USER, SRV_USERS_SYS_TYPE, STS_USER, UserIdentity};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use std::sync::Arc;

/// Stores raw bytes as an IAM record, below the configuration prefix of the system bucket.
async fn store_record(server: &TestServer, path: &str, bytes: &[u8]) {
    let meta = server.app.cells.rt.sys_dirs().meta().to_string();
    server.put_object(&meta, path, bytes).await;
}

const EXPIRED_USER: &str = r#"{"version":1,"credentials":{"accessKey":"gone","secretKey":"gone-secret-key","expiration":"2020-01-01T00:00:00Z","status":"on"},"updatedAt":"2020-01-01T00:00:00Z"}"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_record_that_cannot_be_read_stops_the_load_with_the_name_of_what_failed() {
    let server = TestServer::start("damage-corrupt").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();

    store_record(&server, "config/iam/users/zed/identity.json", b"{not json").await;
    assert!(text(iam.load(&ctx, false).await).contains("unable to load the user `zed`"));
    assert!(iam.load_user_by_access_key(&ctx, "zed", REG_USER).await.is_err());
    assert!(iam.get_user(&ctx, "alice").await.1, "the cache of the users loaded before is kept");
    iam.delete_user(&ctx, "zed", false).await.ok();
    store_record(&server, "config/iam/users/zed/identity.json", EXPIRED_USER.replace("gone", "zed").as_bytes()).await;
    iam.load(&ctx, false).await.unwrap();
    assert!(!iam.get_user(&ctx, "zed").await.1, "an expired user is dropped by the load");

    store_record(&server, "config/iam/groups/broken/members.json", b"{not json").await;
    assert!(text(iam.load(&ctx, false).await).contains("unable to load the group"));
    store_record(&server, "config/iam/groups/broken/members.json", br#"{"version":1,"deleted":true}"#).await;
    iam.load(&ctx, false).await.unwrap();

    store_record(&server, "config/iam/policies/broken/policy.json", b"{not json").await;
    assert!(iam.load(&ctx, false).await.is_err());
    store_record(&server, "config/iam/policies/broken/policy.json", br#"{"version":1,"deleted":true}"#).await;
    iam.load(&ctx, false).await.unwrap();

    store_record(&server, "config/iam/policydb/users/zed.json", b"{not json").await;
    assert!(iam.load(&ctx, false).await.is_err());
    store_record(&server, "config/iam/policydb/users/zed.json", br#"{"version":1,"policy":"readonly","deleted":true}"#).await;
    iam.load(&ctx, false).await.unwrap();
    store_record(&server, "config/iam/policydb/groups/broken.json", b"{not json").await;
    assert!(text(iam.load(&ctx, false).await).contains("unable to load the policy mapping for the group"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_account_or_a_temporary_credential_that_cannot_be_read_stops_the_load() {
    let server = TestServer::start("damage-accounts").await;
    let iam = server.iam();
    let ctx = ctx();
    store_record(&server, "config/iam/service-accounts/svcbroken/identity.json", b"{not json").await;
    assert!(text(iam.load(&ctx, false).await).contains("unable to load the service account"));
    store_record(&server, "config/iam/service-accounts/svcbroken/identity.json", EXPIRED_USER.as_bytes()).await;
    iam.load(&ctx, false).await.unwrap();
    store_record(&server, "config/iam/sts/stsbroken/identity.json", b"{not json").await;
    iam.load(&ctx, false).await.unwrap();
    store_record(&server, "config/iam/policydb/sts-users/ghost.json", b"{not json").await;
    iam.load(&ctx, false).await.unwrap();
    store_record(&server, "config/iam/policydb/sts-users/ghost.json", br#"{"version":1,"policy":"readonly"}"#).await;
    iam.load(&ctx, false).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_account_of_a_virtual_parent_loads_the_policy_mapped_to_the_parent() {
    let server = TestServer::start("damage-virtual-parent").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.set_policy(&ctx, "read-data", policy_of(READ_DATA_POLICY)).await.unwrap();
    iam.policy_db_set(&ctx, MappedPolicyKey { name: "cn=virtual", user_type: STS_USER, is_group: false }, "read-data").await.unwrap();
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    let (account, _) = iam.new_service_account(&ctx, "alice", Vec::new(), NewServiceAccountOpts::default()).await.unwrap();
    // the parent of the account is rewritten to a name that is no user: the load maps its policy through the STS table
    let path = format!("config/iam/service-accounts/{}/identity.json", account.access_key);
    let store = iam.store();
    let mut identity = UserIdentity::default();
    store.iam_storage_api.load_iam_config(&ctx, &mut identity, &path).await.unwrap();
    identity.credentials.parent_user = "cn=virtual".to_string();
    store.iam_storage_api.save_iam_config(&ctx, &identity, &path, Vec::new()).await.unwrap();
    iam.load(&ctx, false).await.unwrap();
    iam.load_service_account(&ctx, &account.access_key).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_name_the_drives_cannot_store_is_refused_when_written_and_absent_when_read() {
    let server = TestServer::start("damage-name").await;
    let iam = server.iam();
    let ctx = ctx();
    let long = "p".repeat(300);
    assert!(iam.set_policy(&ctx, &long, policy_of(READ_DATA_POLICY)).await.is_err());
    iam.load_policy(&ctx, &long).await.unwrap();
    assert!(iam.add_users_to_group(&ctx, &long, Vec::new()).await.is_err());
    assert!(iam.info_policy(&long).is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_store_without_an_object_layer_reports_that_the_server_is_not_initialized() {
    let server = TestServer::start("damage-no-layer").await;
    let auth = AuthCtx::of(server.app);
    let sys = new_iam_sys_with(auth);
    let store = IAMStoreSys { iam_storage_api: Arc::new(new_iam_object_store(None, SRV_USERS_SYS_TYPE.to_string(), auth)), write_mu: Default::default(), group: None, policy: None, auth };
    *sys.store.write() = Some(Arc::new(store));
    assert!(text(sys.load(&ctx(), false).await).contains("not initialized"));
}

const EXPIRED_TOKEN: &[u8] = br#"{"version":1,"credentials":{"accessKey":"old-token","secretKey":"old-token-secret","sessionToken":"not-a-real-token","expiration":"2020-01-01T00:00:00Z","status":"on","parentUser":"alice"},"updatedAt":"2020-01-01T00:00:00Z"}"#;
const EXPIRED_TOMBSTONE: &[u8] = br#"{"version":1,"deleted":true,"expiresAt":"2020-01-01T00:00:00Z","updatedAt":"2020-01-01T00:00:00Z"}"#;

async fn stored(server: &TestServer, path: &str) -> Option<UserIdentity> {
    let mut identity = UserIdentity::default();
    server.iam().store().iam_storage_api.load_iam_config(&ctx(), &mut identity, path).await.ok().map(|()| identity)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_load_removes_the_temporary_credentials_that_expired_and_keeps_the_tombstone_of_an_expired_account() {
    let server = TestServer::start("damage-expiry").await;
    let iam = server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "alice", user_request("alice-secret-key")).await.unwrap();
    store_record(&server, "config/iam/sts/old-token/identity.json", EXPIRED_TOKEN).await;
    store_record(&server, "config/iam/sts/dead-token/identity.json", EXPIRED_TOMBSTONE).await;
    store_record(&server, "config/iam/service-accounts/oldsvc/identity.json", EXPIRED_USER.as_bytes()).await;

    iam.load(&ctx, false).await.unwrap();
    assert!(stored(&server, "config/iam/sts/old-token/identity.json").await.is_none(), "an expired token is removed");
    assert!(stored(&server, "config/iam/sts/dead-token/identity.json").await.is_none(), "so is the tombstone of an expired token");
    let kept = stored(&server, "config/iam/service-accounts/oldsvc/identity.json").await.expect("a reusable key keeps its record");
    assert!(kept.deleted, "as a tombstone, so that an older credential cannot come back");
    assert!(!iam.get_user(&ctx, "oldsvc").await.1);
}
