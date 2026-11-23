//! The server configuration in the backend: load at start-up, the legacy config.json of the releases before the key-value
//! format, and the history of the changes.
use crate::support::TestServer;
use crate::prelude::{Result, auth};
use s3lite_config_svc::{read_server_config_with, save_server_config_with};
use s3lite_config_svc::config::{
    del_server_config_history, list_server_config_history, new_config_sys_with,
    read_server_config_history, save_server_config_history_with,
};
use s3lite_ctx::Ctx;
use s3lite_erasure::env::EngineHost;
use s3lite_iam::AuthPorts;
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::hubs::iam::IamLifecycle;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_service_core::cmd::{AuthCtx, BucketMetadataRegistry, BucketQuotaQueries, ObjectDeleter};
use s3lite_service_core::cmd::hub_ports::{ConfigDir, ConfigDirectories, SiteReplicationStartup, TierConfigReloading};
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

/// The legacy config.json a Go server of the old key-value-less format wrote.
const LEGACY_CONFIG: &str = include_str!("../../../../tests/fixtures/go_legacy/config_v33.json");

fn config_object() -> &'static str {
    "config/config.json"
}

async fn initialize(server: &TestServer) -> Result<()> {
    let config_sys = new_config_sys_with(server.app);
    config_sys.initialize(&*server.objects()).await
}

async fn store_config(server: &TestServer, data: &[u8]) {
    let meta = server.objects().sys_dirs().meta().to_string();
    server.put_object_with(&meta, config_object(), data, ObjectOptions::default()).await.expect("config.json");
}

async fn stored_config(server: &TestServer) -> Result<Vec<u8>> {
    server.read_object(server.objects().sys_dirs().meta(), config_object()).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_legacy_config_json_in_the_backend_is_migrated_and_keeps_the_root_credentials() {
    let server = TestServer::start("config-legacy").await;
    store_config(&server, LEGACY_CONFIG.as_bytes()).await;
    initialize(&server).await.expect("migration");
    assert_eq!(server.app.iam.active_cred.read().access_key, "oracleroot");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_older_versions_of_the_legacy_config_are_brought_to_the_latest_one() {
    for version in ["29", "30", "31", "32"] {
        let server = TestServer::start(&format!("config-v{version}")).await;
        store_config(&server, LEGACY_CONFIG.replacen("\"version\":\"33\"", &format!("\"version\":\"{version}\""), 1).as_bytes()).await;
        initialize(&server).await.unwrap_or_else(|error| panic!("version {version}: {error}"));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_config_json_that_is_not_a_config_is_replaced_by_a_fresh_one() {
    let server = TestServer::start("config-garbage").await;
    store_config(&server, b"[1,2").await;
    initialize(&server).await.expect("a fresh config");
    let stored = stored_config(&server).await.expect("saved");
    serde_json::from_slice::<serde_json::Value>(&stored).expect("the fresh config is JSON");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_missing_config_json_is_created_at_start_up() {
    let server = TestServer::start("config-missing").await;
    let meta = server.objects().sys_dirs().meta().to_string();
    ObjectLayer::delete_object(&*server.objects(), &Ctx::background(), &meta, config_object(), ObjectOptions::default()).await.expect("delete");
    assert!(stored_config(&server).await.is_err());
    initialize(&server).await.expect("fresh config");
    assert!(stored_config(&server).await.is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_legacy_config_file_on_disk_is_read_before_the_backend() {
    let server = TestServer::start("config-file").await;
    let directory = std::env::temp_dir().join(format!("s3lite-config-dir-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    *server.app.cells.rt.config_dir.write() = ConfigDir { path: directory.to_str().unwrap().to_string() }.into();

    std::fs::write(directory.join("config.json.deprecated"), LEGACY_CONFIG).unwrap();
    initialize(&server).await.expect("deprecated file");
    assert_eq!(server.app.iam.active_cred.read().access_key, "oracleroot");

    std::fs::write(directory.join("config.json"), "{ not json").unwrap();
    assert!(initialize(&server).await.is_err(), "a file that cannot be read stops the start-up");
    let _ = std::fs::remove_dir_all(&directory);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_history_of_the_config_lists_reads_and_deletes_entries() {
    let server = TestServer::start("config-history").await;
    let (ctx, objects) = (Ctx::background(), server.objects());
    let auth = AuthCtx::of(server.app);
    for text in ["first", "second", "third"] {
        save_server_config_history_with(server.app.host_ports(), &ctx, &*objects, text.as_bytes().to_vec()).await.expect("save");
    }
    let all = list_server_config_history(&auth, &ctx, &*objects, true, 10).await.expect("list");
    let mut texts: Vec<String> = all.iter().map(|entry| entry.data.clone()).collect();
    texts.sort();
    assert_eq!(texts, ["first", "second", "third"]);
    assert!(all.windows(2).all(|pair| pair[0].create_time <= pair[1].create_time), "oldest first");

    let limited = list_server_config_history(&auth, &ctx, &*objects, false, 2).await.expect("list");
    assert_eq!(limited.len(), 2);
    assert!(limited.iter().all(|entry| entry.data.is_empty()), "no data without the flag");

    let restore_id = all[0].restore_id.clone();
    assert_eq!(read_server_config_history(&auth, &ctx, &*objects, &restore_id).await.unwrap(), all[0].data.as_bytes());
    del_server_config_history(&ctx, &*objects, &restore_id).await.expect("delete");
    assert!(read_server_config_history(&auth, &ctx, &*objects, &restore_id).await.is_err());
    assert_eq!(list_server_config_history(&auth, &ctx, &*objects, false, 10).await.unwrap().len(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_server_config_is_saved_and_read_back_and_a_missing_one_gives_the_defaults() {
    let server = TestServer::start("config-save").await;
    let (ctx, objects) = (Ctx::background(), server.objects());
    let current = read_server_config_with(server.app, &ctx, &*objects, &[]).await.expect("stored config");
    save_server_config_with(server.app.host_ports(), &ctx, &*objects, &current).await.expect("save");
    let again = read_server_config_with(server.app, &ctx, &*objects, &[]).await.expect("read back");
    assert_eq!(serde_json::to_value(&again).unwrap(), serde_json::to_value(&current).unwrap());

    assert!(read_server_config_with(server.app, &ctx, &*objects, b"not json").await.is_err());
    let meta = objects.sys_dirs().meta().to_string();
    ObjectLayer::delete_object(&*objects, &ctx, &meta, config_object(), ObjectOptions::default()).await.expect("delete");
    read_server_config_with(server.app, &ctx, &*objects, &[]).await.expect("defaults without a stored config");
}
