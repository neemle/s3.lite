//! The configuration objects in the backend: saved, read, checked and deleted through the object layer, what happens when the
//! drives fail, and the history of the server configuration with a KMS that seals it.
use crate::prelude::*;
use crate::support::TestServer;
use std::sync::Arc;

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
    check_config(&ctx, &*objects, "test/one.json").await.expect("present");

    delete_config(&ctx, &objects, "test/one.json").await.expect("delete");
    assert!(config_object_missing(&read_config(&ctx, &objects, "test/one.json").await.unwrap_err()));
    assert!(config_object_missing(&check_config(&ctx, &*objects, "test/one.json").await.unwrap_err()));
    assert!(config_object_missing(&delete_config(&ctx, &objects, "test/one.json").await.unwrap_err()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_empty_config_object_counts_as_missing() {
    let server = TestServer::start("store-empty").await;
    let (ctx, objects) = (Ctx::background(), server.objects());
    save_config(&ctx, &objects, "test/empty.json", b"").await.expect("save");
    assert!(config_object_missing(&read_config(&ctx, &objects, "test/empty.json").await.unwrap_err()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failures_of_the_drives_are_reported_as_they_are_and_not_as_a_missing_config() {
    let server = TestServer::start("store-drives").await;
    let (ctx, objects) = (Ctx::background(), server.objects());
    save_config(&ctx, &objects, "test/two.json", b"[1]").await.expect("save");
    for drive in 0..3 {
        std::fs::remove_dir_all(server.drive_directory(drive)).unwrap();
    }
    for error in [
        read_config(&ctx, &objects, "test/two.json").await.unwrap_err(),
        check_config(&ctx, &*objects, "test/two.json").await.unwrap_err(),
        delete_config(&ctx, &objects, "test/two.json").await.unwrap_err(),
        save_config(&ctx, &objects, "test/three.json", b"[2]").await.unwrap_err(),
    ] {
        assert!(!config_object_missing(&error), "{error}");
    }
}

fn kms() -> Arc<s3lite_services::internal::kms::KMS> {
    Arc::new(s3lite_services::internal::kms::new_builtin("test-key", &[7u8; 32]).expect("a builtin key"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_a_kms_the_config_and_its_history_are_sealed_and_read_back() {
    let server = TestServer::start("store-sealed").await;
    *server.app.cfg.kms.write() = Some(kms());
    let (ctx, objects) = (Ctx::background(), server.objects());
    let auth = AuthCtx::of(server.app);

    save_server_config_history_with(&server.app.cfg, &ctx, &*objects, b"first".to_vec()).await.expect("sealed history");
    let history = list_server_config_history(&auth, &ctx, &*objects, true, 10).await.unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].data, "first");
    let meta = objects.sys_dirs().meta().to_string();
    let stored = read_config(&ctx, &objects, &format!("config/history/{}.kv", history[0].restore_id)).await.unwrap();
    assert_ne!(stored, b"first", "the history is sealed on the drives");
    assert!(meta.len() > 0);

    let current = read_server_config_with(server.app, &ctx, &*objects, &[]).await.expect("a config");
    save_server_config_with(&server.app.cfg, &ctx, &*objects, &current).await.expect("sealed config");
    read_server_config_with(server.app, &ctx, &*objects, &[]).await.expect("the sealed config is read back");

    // a history file nobody can open is left out of the listing with data and kept in the one without
    save_config(&ctx, &objects, "config/history/unreadable.kv", b"not sealed by the kms").await.unwrap();
    let with_data = list_server_config_history(&auth, &ctx, &*objects, true, 10).await.unwrap();
    assert_eq!(with_data.len(), 1, "{with_data:?}");
    assert_eq!(list_server_config_history(&auth, &ctx, &*objects, false, 10).await.unwrap().len(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stored_config_the_kms_cannot_open_is_an_error_and_a_broken_store_is_reported() {
    let server = TestServer::start("store-unreadable").await;
    let (ctx, objects) = (Ctx::background(), server.objects());
    save_config(&ctx, &objects, "config/config.json", b"{}").await.unwrap();
    *server.app.cfg.kms.write() = Some(kms());
    assert!(read_server_config_with(server.app, &ctx, &*objects, &[]).await.is_err(), "plain data is not what the KMS sealed");
    for drive in 0..3 {
        std::fs::remove_dir_all(server.drive_directory(drive)).unwrap();
    }
    assert!(read_server_config_with(server.app, &ctx, &*objects, &[]).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_long_history_is_listed_page_by_page_and_stops_at_the_count() {
    let server = TestServer::start("store-long-history").await;
    let (ctx, objects) = (Ctx::background(), server.objects());
    let indexes: Vec<usize> = (0..1005).collect();
    for chunk in indexes.chunks(50) {
        let saves = chunk.iter().map(|index| save_server_config_history_with(&server.app.cfg, &ctx, &*objects, format!("kv {index}").into_bytes()));
        for result in futures::future::join_all(saves).await {
            result.expect("save");
        }
    }
    let auth = AuthCtx::of(server.app);
    assert_eq!(list_server_config_history(&auth, &ctx, &*objects, false, 2000).await.unwrap().len(), 1005, "the second page is read");
    assert_eq!(list_server_config_history(&auth, &ctx, &*objects, false, 3).await.unwrap().len(), 3, "the count ends the listing, not only the page it is reached in");
}
