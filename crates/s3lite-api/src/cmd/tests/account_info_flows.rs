//! The account information of the admin API (`/api/v1/account`): the effective policy and the buckets the caller may list or
//! write, for local users and under a DNS federation or an authorization plugin, and the policies that the account calls
//! read (`/api/v1/policies`).
use anyhow::anyhow;
use async_trait::async_trait;
use crate::cmd::bucket;
use crate::cmd::admin_handlers_site_replication::failed;
use crate::cmd::peer_rest_server::reply;
use crate::cmd::tests::identity_world::{Who, add_user, assume_role, send_as, service_account, start_with_users};
use s3lite_policy::domain::policy;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_services::cmd::{ConfigStoreAccess, IamStoreSlots, PoolDecommissionControl, SrDepsPorts};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use super::server::TestServer;
use crate::internal::config::dns::{DnsError, SrvRecord, Store};
use s3lite_testkit::http_server::{HttpServer, Resp};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;

/// A policy that allows one S3 action on every bucket and object.
fn action_policy(action: &str) -> String {
    json!({"Version": "2012-10-17", "Statement": [{"Effect": "Allow", "Action": [action], "Resource": ["arn:aws:s3:::*"]}]}).to_string()
}

async fn user_with_action(server: &TestServer, name: &str, action: &str) -> Who {
    let policy = format!("only{name}");
    assert_eq!(server.put(&format!("/api/v1/policies/{policy}"), action_policy(action)).await.status, 200);
    add_user(server, name, Some(&policy)).await
}

async fn account(server: &TestServer, who: &Who, query: &str) -> serde_json::Value {
    let reply = send_as(server, who, "GET", &format!("/api/v1/account{query}"), "").await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    reply.json()
}

/// The names of the buckets of the account with their rights, `r` for read and `w` for write.
fn bucket_rights(account: &serde_json::Value) -> Vec<(String, String)> {
    account["Buckets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|bucket| {
            let (read, write) = (bucket["access"]["read"].as_bool().unwrap(), bucket["access"]["write"].as_bool().unwrap());
            (bucket["name"].as_str().unwrap().to_string(), format!("{}{}", if read { "r" } else { "" }, if write { "w" } else { "" }))
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_buckets_of_the_account_are_those_the_caller_may_list_locate_or_write_to() {
    let server = start_with_users("account-buckets").await;
    server.make_bucket("photos").await;
    let lister = user_with_action(&server, "lister", "s3:ListBucket").await;
    let locator = user_with_action(&server, "locator", "s3:GetBucketLocation").await;
    let putter = user_with_action(&server, "putter", "s3:PutObject").await;
    let getter = user_with_action(&server, "getter", "s3:GetObject").await;
    for (who, rights) in [(&lister, "r"), (&locator, "r"), (&putter, "w"), (&Who::user("alice"), "rw"), (&Who::root(), "rw")] {
        assert_eq!(bucket_rights(&account(&server, who, "").await), [("photos".to_string(), rights.to_string())], "{}", who.access_key);
    }
    for who in [&getter, &Who::user("bob")] {
        assert_eq!(account(&server, who, "").await["Buckets"], json!([]), "a caller that may neither list nor write sees no bucket: {}", who.access_key);
    }
    let with_prefixes = account(&server, &lister, "?prefix-usage=true").await;
    assert_eq!(with_prefixes["Buckets"][0]["name"], "photos", "{with_prefixes}");
    assert_eq!(with_prefixes["Policy"]["Statement"][0]["Action"], json!(["s3:ListBucket"]), "{with_prefixes}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_policy_of_the_account_is_the_console_admin_policy_for_the_owner_and_the_attached_ones_for_the_others() {
    let server = start_with_users("account-policy").await;
    let owner = account(&server, &Who::root(), "").await;
    assert_eq!(owner["AccountName"], "rootaccesskey");
    assert_eq!(owner["Policy"]["Statement"][0]["Action"], json!(["admin:*"]), "{owner}");
    let temp_of_alice = assume_role(&server, &Who::user("alice"), None).await;
    let service_of_alice = service_account(&server, &Who::user("alice"), json!({})).await;
    for who in [Who::user("alice"), temp_of_alice, service_of_alice] {
        let info = account(&server, &who, "").await;
        assert_eq!(info["AccountName"], "alice", "the account of a derived credential is the account of its parent");
        assert_eq!(info["Policy"]["Statement"][0]["Action"], json!(["s3:*"]), "{info}");
    }
    let no_policy = account(&server, &Who::user("bob"), "").await;
    assert_eq!(no_policy["Policy"], json!({"Version": "", "Statement": null}), "{no_policy}");
}

/// A DNS store that lists what it is given, or fails.
struct ListedBuckets(parking_lot::Mutex<Option<anyhow::Result<HashMap<String, Vec<SrvRecord>>>>>);

#[async_trait::async_trait]
impl Store for ListedBuckets {
    async fn put(&self, _: &str) -> anyhow::Result<()> {
        Ok(())
    }
    async fn get_value(&self, _: &str) -> anyhow::Result<Vec<SrvRecord>> {
        Ok(Vec::new())
    }
    async fn delete(&self, _: &str) -> anyhow::Result<()> {
        Ok(())
    }
    async fn list_all(&self) -> anyhow::Result<HashMap<String, Vec<SrvRecord>>> {
        self.0.lock().take().expect("one listing per call")
    }
    async fn delete_record(&self, _: SrvRecord) -> anyhow::Result<()> {
        Ok(())
    }
    async fn close(&self) -> anyhow::Result<()> {
        Ok(())
    }
    fn string(&self) -> String {
        "listed".to_string()
    }
}

fn federated(server: &TestServer, listing: anyhow::Result<HashMap<String, Vec<SrvRecord>>>) {
    *server.app.cells.cfg.dns_config.write() = Some(Arc::new(ListedBuckets(parking_lot::Mutex::new(Some(listing)))) as Arc<dyn Store>);
    server.app.cells.cfg.bucket_federation.store(true, std::sync::atomic::Ordering::SeqCst);
}

#[tokio::test(flavor = "multi_thread")]
async fn under_a_federation_the_buckets_of_the_account_come_from_the_dns_store_sorted_by_name() {
    let server = start_with_users("account-federation").await;
    server.make_bucket("local").await;
    let record = |key: &str| vec![SrvRecord { key: key.to_string(), ..Default::default() }];
    federated(&server, Ok(HashMap::from([("zeta".to_string(), record("zeta")), ("alpha".to_string(), record("alpha"))])));
    let names: Vec<String> = bucket_rights(&account(&server, &Who::root(), "").await).into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["alpha", "zeta"], "the buckets of the federation, not the local ones");
    for ignored in [DnsError::NoEntriesFound, DnsError::DomainMissing] {
        federated(&server, Err(ignored.into()));
        assert_eq!(account(&server, &Who::root(), "").await["Buckets"], json!([]));
    }
    federated(&server, Ok(HashMap::new()));
    server.app.cells.cfg.bucket_federation.store(false, std::sync::atomic::Ordering::SeqCst);
    let local: Vec<String> = bucket_rights(&account(&server, &Who::root(), "").await).into_iter().map(|(name, _)| name).collect();
    assert_eq!(local, ["local"], "a DNS store without the federation is not asked for the buckets");
    federated(&server, Err(anyhow::anyhow!("etcd is down")));
    let failed = server.get("/api/v1/account").await;
    assert_eq!(failed.status, 500, "{}", failed.text());
    assert!(failed.text().contains("etcd is down"), "{}", failed.text());
    server.app.cells.cfg.bucket_federation.store(false, std::sync::atomic::Ordering::SeqCst);
}

#[tokio::test(flavor = "multi_thread")]
async fn under_an_authorization_plugin_every_account_has_the_console_admin_policy_and_the_plugin_decides() {
    let plugin = HttpServer::start(|_, request| {
        let input: serde_json::Value = serde_json::from_slice(&request.body).unwrap_or_default();
        Resp::json(200, &json!({"result": input["input"]["account"] != "bob"}))
    });
    let server = TestServer::start_configured("account-plugin", &[format!("policy_plugin url={}", plugin.base())]).await;
    assert_eq!(server.put("/api/v1/users/alice", r#"{"secretKey":"alice-secret-123","status":"enabled"}"#).await.status, 200);
    assert_eq!(server.put("/api/v1/users/bob", r#"{"secretKey":"bob-secret-123","status":"enabled"}"#).await.status, 200);
    let alice = account(&server, &Who::user("alice"), "").await;
    assert_eq!(alice["Policy"]["Statement"][0]["Action"], json!(["admin:*"]), "{alice}");
    let denied = send_as(&server, &Who::user("bob"), "GET", "/api/v1/users", "").await;
    assert_eq!(denied.status, 403, "the plugin refuses bob: {}", denied.text());
    let allowed = send_as(&server, &Who::user("alice"), "GET", "/api/v1/users", "").await;
    assert_eq!(allowed.status, 200, "{}", allowed.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_policy_is_read_by_name_in_both_versions_and_the_lists_are_by_bucket_or_in_full() {
    let server = start_with_users("account-policies").await;
    let plain = server.get("/api/v1/policies/readonly").await;
    assert_eq!(plain.status, 200, "{}", plain.text());
    assert_eq!(plain.json()["Version"], "2012-10-17", "{}", plain.text());
    let versioned = server.get("/api/v1/policies/readonly?v=2").await;
    assert_eq!(versioned.json()["PolicyName"], "readonly", "{}", versioned.text());
    assert!(versioned.json()["Policy"]["Statement"].is_array(), "{}", versioned.text());
    let wrong_version = server.get("/api/v1/policies/readonly?v=3").await;
    assert_eq!(wrong_version.status, 500, "{}", wrong_version.text());
    assert!(wrong_version.text().contains("invalid version parameter"), "{}", wrong_version.text());
    let several = server.get("/api/v1/policies/readonly%2Cwriteonly").await;
    assert_eq!(several.status, 400, "{}", several.text());
    let all = server.get("/api/v1/policies").await.json();
    assert!(all.as_object().unwrap().contains_key("readonly") && all.as_object().unwrap().contains_key("adminonly"), "{all}");
    let of_bucket = server.get("/api/v1/policies?bucket=photos").await;
    assert_eq!(of_bucket.status, 200, "{}", of_bucket.text());
    assert!(of_bucket.json().as_object().unwrap().contains_key("readwrite"), "the policies that cover the bucket: {}", of_bucket.text());
    assert!(!of_bucket.json().as_object().unwrap().contains_key("adminonly"), "{}", of_bucket.text());
}
