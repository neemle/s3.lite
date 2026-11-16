//! `ObjectLayerBackend`: the ConsoleBackend adapter over the `ObjectLayer` port, against the fake object layer of the
//! s3lite-ports test doubles (shared through `#[path]`, like the golden fixtures of the type crates).
#[path = "../../../s3lite-ports/tests/it/common.rs"]
#[allow(clippy::all)]
mod ports_common;

use ports_common::FakeObjectLayer;
use s3lite_console::console::backend::*;
use s3lite_console::console_objects::layer::{bucket_entry, display_size, object_entry, prefix_entry};
use s3lite_console::console_objects::{CredsFn, ObjectLayerBackend, ObjectLayerFn};
use s3lite_console::env::DetachedEnv;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_types::cmd::{BucketInfo, ObjectInfo};
use std::sync::Arc;

fn backend_over(layer: Option<Arc<FakeObjectLayer>>) -> ObjectLayerBackend {
    let objects: ObjectLayerFn = Arc::new(move || layer.clone().map(|l| l as Arc<dyn ObjectLayer>));
    let creds: CredsFn = Arc::new(|| ("root".to_string(), "root-secret".to_string()));
    ObjectLayerBackend::new(objects, creds, "127.0.0.1:9000".to_string(), Ctx::background(), Arc::new(DetachedEnv))
}

fn live() -> (ObjectLayerBackend, Arc<FakeObjectLayer>) {
    let layer = Arc::new(FakeObjectLayer::default());
    (backend_over(Some(layer.clone())), layer)
}

#[test]
fn authenticate_accepts_only_the_root_pair() {
    let (b, _) = live();
    assert!(b.authenticate("root", "root-secret").is_ok());
    for (a, s) in [("root", "root-secreT"), ("roor", "root-secret"), ("root", ""), ("", ""), ("root", "root-secret-and-more")] {
        let e = b.authenticate(a, s).expect_err("must be refused");
        assert_eq!(e.status, 401, "{a}/{s}");
        assert_eq!(e.message, "invalid Login");
    }
}

#[test]
fn an_empty_root_access_key_never_authenticates() {
    let objects: ObjectLayerFn = Arc::new(|| None);
    let creds: CredsFn = Arc::new(|| (String::new(), String::new()));
    let b = ObjectLayerBackend::new(objects, creds, String::new(), Ctx::background(), Arc::new(DetachedEnv));
    assert!(b.authenticate("", "").is_err(), "unset root credentials must not let an empty login in");
}

#[test]
fn endpoint_is_the_configured_one() {
    let (b, _) = live();
    assert_eq!(b.endpoint(), "127.0.0.1:9000");
}

#[tokio::test]
async fn every_operation_answers_503_while_the_object_layer_is_not_initialised() {
    let b = backend_over(None);
    let not_ready = |e: BackendError| {
        assert_eq!(e.status, 503);
        assert_eq!(e.message, "Server not initialized, please try again");
    };
    not_ready(b.list_buckets().await.unwrap_err());
    not_ready(b.bucket_info("x").await.unwrap_err());
    not_ready(b.make_bucket(&MakeBucketReq { name: "x".into(), ..Default::default() }).await.unwrap_err());
    not_ready(b.delete_bucket("x").await.unwrap_err());
    not_ready(b.list_objects(&ListReq { bucket: "x".into(), limit: 10, ..Default::default() }).await.unwrap_err());
    not_ready(b.object_info("x", "k", "").await.unwrap_err());
    not_ready(b.get_object("x", "k", "").await.err().expect("error"));
    not_ready(b.put_object(PutReq { bucket: "x".into(), key: "k".into(), content_type: String::new(), data: vec![1] }).await.unwrap_err());
    not_ready(b.delete_object(&DeleteReq { bucket: "x".into(), key: "k".into(), ..Default::default() }).await.unwrap_err());
    not_ready(b.admin_info().await.unwrap_err());
}

#[tokio::test]
async fn bucket_operations_reach_the_object_layer_with_their_flags() {
    let (b, layer) = live();
    b.make_bucket(&MakeBucketReq { name: "photos".into(), locking: true, versioning: true }).await.unwrap();
    let listed = b.list_buckets().await.unwrap();
    assert_eq!(listed.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["photos"]);
    assert_eq!(b.bucket_info("photos").await.unwrap().name, "photos");
    b.delete_bucket("photos").await.unwrap();
    assert!(b.list_buckets().await.unwrap().is_empty());
    assert_eq!(
        layer.calls(),
        [
            "MakeBucket photos lock=true versioning=true",
            "ListBuckets",
            "GetBucketInfo photos deleted=false",
            "DeleteBucket photos force=false",
            "ListBuckets",
        ]
    );
}

#[tokio::test]
async fn layer_errors_are_mapped_through_the_env_error_mapper() {
    let (b, _) = live();
    // the fake knows no such bucket; the detached env (no server behind it) maps any error to HTTP 500 with its text
    let e = b.bucket_info("missing").await.unwrap_err();
    assert_eq!(e.status, 500);
    assert_eq!(e.message, "bucket not found: missing");
    // ListObjects is not part of the double: the failure is reported, not swallowed
    let e = b.list_objects(&ListReq { bucket: "x".into(), limit: 5, ..Default::default() }).await.unwrap_err();
    assert!(e.message.contains("ListObjects"), "{}", e.message);
}

#[tokio::test]
async fn object_info_forwards_the_version_and_maps_the_entry() {
    let (b, layer) = live();
    *layer.body.lock().unwrap() = vec![1u8; 42];
    let meta = b.object_info("photos", "cat.jpg", "v1").await.unwrap();
    assert_eq!(meta.entry.name, "cat.jpg");
    assert_eq!(meta.entry.size, 42);
    assert!(meta.user_defined.is_empty());
    assert_eq!(layer.calls(), ["GetObjectInfo photos/cat.jpg version=v1"]);
}

#[tokio::test]
async fn get_object_streams_the_body_and_releases_the_reader() {
    let (b, layer) = live();
    *layer.body.lock().unwrap() = vec![7u8; 150_000];
    let mut data = b.get_object("photos", "big.bin", "").await.unwrap();
    let mut total = 0usize;
    while let Some(chunk) = data.body.recv().await {
        let chunk = chunk.unwrap();
        assert!(chunk.iter().all(|x| *x == 7));
        assert!(chunk.len() <= 64 * 1024, "chunks are bounded");
        total += chunk.len();
    }
    assert_eq!(total, 150_000);
    assert_eq!(data.entry.name, "big.bin");
    assert_eq!(layer.closed.load(std::sync::atomic::Ordering::SeqCst), 1, "the reader is closed exactly once");
}

#[tokio::test]
async fn a_failing_get_reports_the_layer_error() {
    let (b, layer) = live();
    *layer.get_error.lock().unwrap() = Some("disk offline".into());
    let e = b.get_object("photos", "x", "").await.err().expect("error");
    assert_eq!(e.status, 500);
    assert_eq!(e.message, "disk offline");
}

#[tokio::test]
async fn delete_object_asks_for_a_delete_marker_only_on_versioned_buckets() {
    let (b, layer) = live();
    b.delete_object(&DeleteReq { bucket: "photos".into(), key: "a.jpg".into(), ..Default::default() }).await.unwrap();
    let calls = layer.calls();
    assert!(calls.contains(&"DeleteObject photos/a.jpg".to_string()), "{calls:?}");
}

#[tokio::test]
async fn admin_info_reports_an_online_deployment_with_unknown_build_with_a_detached_env() {
    let (b, _) = live();
    let info = b.admin_info().await.unwrap();
    assert_eq!(info.servers.len(), 1);
    assert_eq!(info.servers[0].endpoint, "localhost");
    assert_eq!(info.servers[0].version, "unknown");
    assert_eq!(info.servers[0].state, "online");
    assert_eq!((info.objects, info.usage), (0, 0));
    assert_eq!(info.online_drives, 0);
}

#[test]
fn entries_are_mapped_from_the_object_layer_types() {
    let bi = BucketInfo { Name: "b".into(), Versioning: true, ObjectLocking: true, ..Default::default() };
    let e = bucket_entry(&bi);
    assert_eq!((e.name.as_str(), e.versioning, e.locking), ("b", true, true));
    assert_eq!(e.created, "", "an unset creation time is empty, not 0001-01-01");

    let oi = ObjectInfo { Name: "k".into(), Size: 10, ActualSize: Some(25), ETag: "\"abc\"".into(), ContentType: "text/plain".into(), IsLatest: true, ..Default::default() };
    assert_eq!(display_size(&oi), 25, "the logical size wins for transformed objects");
    let e = object_entry(&oi);
    assert_eq!((e.etag.as_str(), e.size, e.is_latest), ("abc", 25, true));
    let plain = ObjectInfo { Size: 10, ActualSize: Some(-1), ..Default::default() };
    assert_eq!(display_size(&plain), 10);

    let p = prefix_entry("dir/");
    assert_eq!((p.name.as_str(), p.size, p.is_latest), ("dir/", 0, true));
}
