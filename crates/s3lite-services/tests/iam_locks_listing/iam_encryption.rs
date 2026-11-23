//! What IAM stores is encrypted when the server has a KMS, and what an older server wrote under the root credentials is
//! still read.
use crate::common::{ctx, user_request};
use crate::memory_etcd::MemoryEtcd;
use crate::server::{Setup, TestServer};
use base64::Engine as _;
use s3lite_erasure::env::EngineHost;
use s3lite_iam::IamStoreSlots;
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::hubs::iam::{CredentialLookup, GroupAdministration, IamPeerReload, UserAdministration};
use s3lite_ports::ports::iam::IAMStorageAPI;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{ObjectIO, etcd, iam};
use s3lite_service_core::cmd::hub_ports::IamPeerBroadcast;
use s3lite_types::reloc::iam::{REG_USER, UserIdentity};
use s3lite_types::reloc::usage_cache::LegacyUsageCache;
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

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

/// Whether the plain text is in a file somewhere below the directory.
fn found_in_files(directory: &std::path::Path, needle: &[u8]) -> bool {
    let Ok(entries) = std::fs::read_dir(directory) else { return false };
    entries.flatten().any(|entry| {
        let path = entry.path();
        if path.is_dir() {
            found_in_files(&path, needle)
        } else {
            std::fs::read(&path).is_ok_and(|bytes| contains(&bytes, needle))
        }
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn records_are_stored_encrypted_when_a_kms_is_configured_and_read_back() {
    let server = TestServer::start_with("encryption-object", Setup { pools: 1, kms: true, ..Default::default() }).await;
    let iam = server.iam();
    let ctx = ctx();
    iam.create_user(&ctx, "alice", user_request("alice-plain-secret")).await.unwrap();
    iam.add_users_to_group(&ctx, "devs", vec!["alice".to_string()]).await.unwrap();
    assert!(!found_in_files(&server.meta_path(0, "config/iam"), b"alice-plain-secret"), "the secret key is not stored in the clear");
    iam.load(&ctx, false).await.unwrap();
    assert_eq!(iam.check_key(&ctx, "alice").await.unwrap().0.credentials.secret_key, "alice-plain-secret");
    iam.load_user_by_access_key(&ctx, "alice", REG_USER).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn records_in_the_etcd_are_encrypted_too() {
    let etcd = MemoryEtcd::new();
    let server = TestServer::start_with("encryption-etcd", Setup { pools: 1, kms: true, etcd: Some(etcd.client("s3lite/")), ..Default::default() }).await;
    let iam = server.iam();
    iam.create_user(&ctx(), "alice", user_request("alice-plain-secret")).await.unwrap();
    let stored = etcd.value("s3lite/config/iam/users/alice/identity.json").unwrap();
    assert!(!contains(&stored, b"alice-plain-secret"));
    iam.load(&ctx(), false).await.unwrap();
    assert!(iam.get_user(&ctx(), "alice").await.1);
}

/// The vectors of records the Go server wrote: the root credentials and the encrypted records under them.
fn vectors() -> serde_json::Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/go_iam/crypto_vectors.json");
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_record_an_older_server_encrypted_with_the_root_credentials_is_still_read() {
    let server = TestServer::start_with("encryption-legacy", Setup { pools: 1, root: Some(("rootuser", "rootsecret123")), ..Default::default() }).await;
    let iam = server.iam();
    let vectors = vectors();
    let encrypted = base64::engine::general_purpose::STANDARD.decode(vectors["madminAES"].as_str().unwrap()).unwrap();
    let meta = server.app.cells.rt.sys_dirs().meta().to_string();
    server.put_object(&meta, vectors["iamObjPath"].as_str().unwrap(), &encrypted).await;
    iam.load_user_by_access_key(&ctx(), "alice", REG_USER).await.unwrap();
    assert_eq!(iam.check_key(&ctx(), "alice").await.unwrap().0.credentials.secret_key, "alicesecret123");

    server.put_object(&meta, "config/iam/users/zed/identity.json", &[0xff, 0xfe, 0xfd, 0x00, 0x01]).await;
    assert!(iam.load_user_by_access_key(&ctx(), "zed", REG_USER).await.is_err(), "bytes nothing can decrypt");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bytes_nothing_can_decrypt_are_refused_with_a_kms_too() {
    let server = TestServer::start_with("encryption-garbage", Setup { pools: 1, kms: true, ..Default::default() }).await;
    let meta = server.app.cells.rt.sys_dirs().meta().to_string();
    server.put_object(&meta, "config/iam/users/zed/identity.json", &[0xff, 0xfe, 0xfd, 0x00, 0x01]).await;
    assert!(server.iam().load_user_by_access_key(&ctx(), "zed", REG_USER).await.is_err());
    let canceled = ctx().child();
    canceled.cancel();
    let store = server.iam().store();
    let mut identity = UserIdentity::default();
    assert!(store.iam_storage_api.load_iam_config(&canceled, &mut identity, "config/iam/users/zed/identity.json").await.is_err());
}
