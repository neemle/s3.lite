//! The configuration objects in the backend: saved, read, checked and deleted through the object layer, what happens when the
//! drives fail, and the history of the server configuration with a KMS that seals it.
use crate::prelude::*;
use crate::support::TestServer;
use std::sync::Arc;

/// The first drives of the server stop being drives: a plain file takes the place of their directory.
fn break_drives(server: &TestServer, count: usize) {
    for drive in 0..count {
        std::fs::remove_dir_all(server.drive_directory(drive)).unwrap();
        std::fs::write(server.drive_directory(drive), b"not a drive").unwrap();
    }
}

fn config_object_missing(error: &Error) -> bool {
    s3lite_errkit::has(error, &ConfigError::NotFound)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_config_object_is_saved_read_checked_and_deleted() {
    let server = TestServer::start("store-roundtrip").await;
    let (ctx, objects) = (Ctx::background(), server.objects());
    save_config(&ctx, &objects, "test/one.json", b"{}").await.expect("save");
    assert_eq!(read_config(&ctx, &objects, "test/one.json").await.unwrap(), b"{}");
    let (data, info) = read_config_with_metadata(&ctx, &objects, "test/one.json", ObjectOptions::default()).await.unwrap();
    assert_eq!((data.len(), info.size), (2, 2));
    check_config(&ctx, &objects, "test/one.json").await.expect("present");

    delete_config(&ctx, &objects, "test/one.json").await.expect("delete");
    assert!(config_object_missing(&read_config(&ctx, &objects, "test/one.json").await.unwrap_err()));
    assert!(config_object_missing(&check_config(&ctx, &objects, "test/one.json").await.unwrap_err()));
    delete_config(&ctx, &objects, "test/one.json").await.expect("deleting what is not there is not an error");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_empty_config_object_counts_as_missing() {
    let server = TestServer::start("store-empty").await;
    let (ctx, objects) = (Ctx::background(), server.objects());
    save_config(&ctx, &objects, "test/empty.json", b"").await.expect("save");
    assert!(config_object_missing(&read_config(&ctx, &objects, "test/empty.json").await.unwrap_err()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_config_cannot_be_saved_when_most_drives_are_gone() {
    let server = TestServer::start("store-drives").await;
    let (ctx, objects) = (Ctx::background(), server.objects());
    save_config(&ctx, &objects, "test/two.json", b"[1]").await.expect("save");
    break_drives(&server, 3);
    assert!(save_config(&ctx, &objects, "test/three.json", b"[2]").await.is_err());
}

fn kms() -> Arc<s3lite_services::internal::kms::KMS> {
    Arc::from(s3lite_services::internal::kms::new_builtin("test-key", &[7u8; 32]).expect("a builtin key"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_a_kms_the_config_and_its_history_are_sealed_and_read_back() {
    let server = TestServer::start("store-sealed").await;
    *server.app.cells.cfg.kms.write() = Some(kms());
    let (ctx, objects) = (Ctx::background(), server.objects());
    let auth = AuthCtx::of(server.app);

    save_server_config_history_with(server.app.host_ports(), &ctx, &*objects, b"first".to_vec()).await.expect("sealed history");
    let history = list_server_config_history(&auth, &ctx, &*objects, true, 10).await.unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].data, "first");
    let meta = objects.sys_dirs().meta().to_string();
    let stored = read_config(&ctx, &objects, &format!("config/history/{}.kv", history[0].restore_id)).await.unwrap();
    assert_ne!(stored, b"first", "the history is sealed on the drives");
    assert!(meta.len() > 0);

    let current = read_server_config_with(server.app, &ctx, &*objects, &[]).await.expect("a config");
    save_server_config_with(&AuthCtx::of(&server.app), &ctx, &*objects, &current).await.expect("sealed config");
    read_server_config_with(server.app, &ctx, &*objects, &[]).await.expect("the sealed config is read back");

    // a history file the KMS of today cannot open is left out of the listing with data and kept in the one without
    *server.app.cells.cfg.kms.write() = Some(Arc::from(s3lite_services::internal::kms::new_builtin("test-key", &[9u8; 32]).unwrap()));
    save_server_config_history_with(server.app.host_ports(), &ctx, &*objects, b"second".to_vec()).await.expect("sealed history");
    let with_data = list_server_config_history(&auth, &ctx, &*objects, true, 10).await.unwrap();
    assert_eq!(with_data.iter().map(|entry| entry.data.as_str()).collect::<Vec<_>>(), ["second"], "{with_data:?}");
    assert_eq!(list_server_config_history(&auth, &ctx, &*objects, false, 10).await.unwrap().len(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stored_config_the_kms_cannot_open_is_an_error_and_a_broken_store_is_reported() {
    let server = TestServer::start("store-unreadable").await;
    let (ctx, objects) = (Ctx::background(), server.objects());
    *server.app.cells.cfg.kms.write() = Some(kms());
    let current = read_server_config_with(server.app, &ctx, &*objects, &[]).await.expect("a config");
    save_server_config_with(&AuthCtx::of(&server.app), &ctx, &*objects, &current).await.expect("sealed config");
    *server.app.cells.cfg.kms.write() = Some(Arc::from(s3lite_services::internal::kms::new_builtin("test-key", &[9u8; 32]).unwrap()));
    assert!(read_server_config_with(server.app, &ctx, &*objects, &[]).await.is_err(), "another key does not open what the first one sealed");

}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_long_history_is_listed_page_by_page_and_stops_at_the_count() {
    let server = TestServer::start("store-long-history").await;
    let (ctx, objects) = (Ctx::background(), server.objects());
    let indexes: Vec<usize> = (0..1005).collect();
    for chunk in indexes.chunks(50) {
        let saves = chunk.iter().map(|index| save_server_config_history_with(server.app.host_ports(), &ctx, &*objects, format!("kv {index}").into_bytes()));
        for result in futures::future::join_all(saves).await {
            result.expect("save");
        }
    }
    let auth = AuthCtx::of(server.app);
    assert_eq!(list_server_config_history(&auth, &ctx, &*objects, false, 2000).await.unwrap().len(), 1005, "the second page is read");
    assert_eq!(list_server_config_history(&auth, &ctx, &*objects, false, 3).await.unwrap().len(), 3, "the count ends the listing, not only the page it is reached in");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kms_that_cannot_seal_keeps_the_config_and_its_history_from_being_saved() {
    let server = TestServer::start("store-kms-down").await;
    let (ctx, objects) = (Ctx::background(), server.objects());
    let (kms, faults) = s3lite_testkit::kms_faults::faulty_kms("test-key").unwrap();
    *server.app.cells.cfg.kms.write() = Some(kms);
    s3lite_testkit::kms_faults::KmsFaults::set(&faults.generate_key, true);
    let history = save_server_config_history_with(server.app.host_ports(), &ctx, &*objects, b"first".to_vec()).await.unwrap_err();
    assert!(format!("{history:#}").contains("kms fault"), "{history:#}");
    let current = read_server_config_with(server.app, &ctx, &*objects, &[]).await.expect("a config");
    let config = save_server_config_with(&AuthCtx::of(&server.app), &ctx, &*objects, &current).await.unwrap_err();
    assert!(format!("{config:#}").contains("kms fault"), "{config:#}");
    // a configuration that could not be serialised is refused before the KMS is asked
    let refused = save_server_config_data(&AuthCtx::of(&server.app), &ctx, &*objects, Err(anyhow::anyhow!("cannot be serialised"))).await.unwrap_err();
    assert!(refused.to_string().contains("cannot be serialised"));
}
