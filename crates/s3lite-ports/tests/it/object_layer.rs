//! The `ObjectLayer` contract through the blanket forwarding impls (`Arc<T>`, `&T`) and the `GetObject` adapter.
use crate::common::*;
use s3lite_ports::cmd::object_api_interface::{
    BucketOptions, DeleteBucketOptions, GetObject, GetObjectTarget, MakeBucketOptions, ObjectOptions,
};
use s3lite_ports::ports::object::{ListObjectsArgs, ObjectLayer, ObjectRef};
use std::sync::Arc;

/// Drives a fixed sequence of calls through whatever `ObjectLayer` it is given and returns what came back.
async fn exercise<L: ObjectLayer + ?Sized>(l: &L) -> Vec<String> {
    let c = ctx();
    let mut out = Vec::new();
    l.MakeBucket(&c, "photos", MakeBucketOptions { LockEnabled: true, ..Default::default() }).await.unwrap();
    out.push(format!("info={}", l.GetBucketInfo(&c, "photos", BucketOptions::default()).await.unwrap().Name));
    out.push(format!("missing={}", l.GetBucketInfo(&c, "nope", BucketOptions { Deleted: true, ..Default::default() }).await.unwrap_err()));
    out.push(format!("buckets={}", l.ListBuckets(&c, BucketOptions::default()).await.unwrap().len()));
    let oi = l
        .GetObjectInfo(&c, "photos", "a.jpg", ObjectOptions { VersionID: "v1".to_string(), ..Default::default() })
        .await
        .unwrap();
    out.push(format!("object={}/{}", oi.Bucket, oi.Name));
    let del = l.DeleteObject(&c, "photos", "a.jpg", ObjectOptions { Versioned: true, ..Default::default() }).await.unwrap();
    out.push(format!("delete_marker={}", del.DeleteMarker));
    let (deleted, errs) = l.DeleteObjects(&c, "photos", vec![Default::default(), Default::default()], ObjectOptions::default()).await;
    out.push(format!("deleted={} errs={}", deleted.len(), errs.iter().filter(|e| e.is_some()).count()));
    out.push(format!("legacy={} counts={:?} disks={}", l.Legacy(), l.SetDriveCounts(), l.GetDisks(1, 2).unwrap().len()));
    let _ = l.BackendInfo();
    let _ = l.StorageInfo(&c, true).await;
    let _ = l.LocalStorageInfo(&c, false).await;
    let (item, err) = l.HealObject(&c, ObjectRef::new("photos", "a.jpg"), "v1", Default::default()).await;
    out.push(format!("heal={}/{} err={}", item.Bucket, item.Object, err.unwrap()));
    let _ = l.Health(&c, Default::default()).await;
    let _lock = l.NewNSLock("photos", &["x", "y"]);
    let _lock = l.NewObjectNSLock("photos", "a.jpg");
    l.DeleteBucket(&c, "photos", DeleteBucketOptions { Force: true, ..Default::default() }).await.unwrap();
    // a method the double does not implement must surface its error through every layer of forwarding
    let unsupported = l
        .ListObjects(&c, ListObjectsArgs { bucket: "photos", prefix: "", marker: "", delimiter: "/", maxKeys: 10 })
        .await
        .err()
        .map(|e| e.to_string());
    out.push(format!("unsupported={}", unsupported.unwrap()));
    l.Shutdown(&c).await.unwrap();
    out
}

#[tokio::test]
async fn forwarding_impls_reach_the_inner_layer_with_the_same_arguments_and_results() {
    let direct = FakeObjectLayer::default();
    let direct_out = exercise(&direct).await;

    let arc = Arc::new(FakeObjectLayer::default());
    let arc_out = exercise(&arc).await; // <Arc<FakeObjectLayer> as ObjectLayer>
    let by_ref = FakeObjectLayer::default();
    let ref_out = exercise(&&by_ref).await; // <&FakeObjectLayer as ObjectLayer>
    let dyn_arc: Arc<dyn ObjectLayer> = Arc::new(FakeObjectLayer::default());
    let dyn_out = exercise(&dyn_arc).await; // <Arc<dyn ObjectLayer> as ObjectLayer>

    assert_eq!(arc_out, direct_out);
    assert_eq!(ref_out, direct_out);
    assert_eq!(dyn_out, direct_out);
    assert_eq!(arc.calls(), direct.calls(), "the inner layer sees the same calls through the Arc forwarder");
    assert_eq!(by_ref.calls(), direct.calls(), "and through the reference forwarder");
    // the sequence is the contract: every call arrives exactly once, in order, with its arguments
    let calls = direct.calls();
    assert_eq!(calls[0], "MakeBucket photos lock=true versioning=false");
    assert_eq!(calls[1], "GetBucketInfo photos deleted=false");
    assert_eq!(calls[2], "GetBucketInfo nope deleted=true");
    assert!(calls.contains(&"GetObjectInfo photos/a.jpg version=v1".to_string()));
    assert!(calls.contains(&"DeleteObjects photos n=2".to_string()));
    assert!(calls.contains(&"GetDisks 1 2".to_string()));
    assert!(calls.contains(&"NewNSLock photos x,y".to_string()));
    assert!(calls.contains(&"DeleteBucket photos force=true".to_string()));
    assert_eq!(calls.last().unwrap(), "Shutdown");
    assert!(direct_out.contains(&"delete_marker=true".to_string()));
    assert!(direct_out.contains(&"deleted=2 errs=0".to_string()));
    assert!(direct_out.iter().any(|l| l.starts_with("unsupported=fake: ListObjects")));
}

#[tokio::test]
async fn the_options_reach_the_layer_unchanged_through_the_forwarders() {
    let arc = Arc::new(FakeObjectLayer::default());
    let opts = ObjectOptions { VersionID: "v9".to_string(), NoLock: true, PartNumber: 4, ..Default::default() };
    <Arc<FakeObjectLayer> as ObjectLayer>::GetObjectInfo(&arc, &ctx(), "b", "o", opts).await.unwrap();
    let seen = arc.last_opts.lock().unwrap().clone().unwrap();
    assert_eq!((seen.VersionID.as_str(), seen.NoLock, seen.PartNumber), ("v9", true, 4));
}

struct FailWriter;
impl tokio::io::AsyncWrite for FailWriter {
    fn poll_write(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>, _: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        std::task::Poll::Ready(Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "writer closed")))
    }
    fn poll_flush(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
}

#[tokio::test]
async fn get_object_copies_the_body_to_the_writer_and_closes_the_reader() {
    let layer = FakeObjectLayer::default();
    // bigger than the 32 KiB copy buffer of the adapter, so it needs more than one read
    let body: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
    *layer.body.lock().unwrap() = body.clone();
    let mut sink: Vec<u8> = Vec::new();
    GetObject(&ctx(), &layer, GetObjectTarget { bucket: "photos", object: "a.jpg", startOffset: 5, length: 10, etag: "\"abc\"" }, &mut sink, ObjectOptions::default()).await.unwrap();
    assert_eq!(sink, body, "the double ignores the range, so the whole body arrives, in order");
    // the adapter asks for [start, start+length) and passes the ETag header
    assert_eq!(layer.calls(), vec!["GetObjectNInfo photos/a.jpg etag=\"abc\" range=5-15".to_string()]);
    assert_eq!(layer.closed.load(std::sync::atomic::Ordering::SeqCst), 1, "the reader (and its lock) is released exactly once");

    // without an ETag no precondition header is sent
    let layer = FakeObjectLayer::default();
    let mut sink: Vec<u8> = Vec::new();
    GetObject(&ctx(), &layer, GetObjectTarget { bucket: "b", object: "o", startOffset: 0, length: 0, etag: "" }, &mut sink, ObjectOptions::default()).await.unwrap();
    assert_eq!(layer.calls(), vec!["GetObjectNInfo b/o etag= range=0-0".to_string()]);
    assert!(sink.is_empty());
}

#[tokio::test]
async fn get_object_reports_a_failing_writer() {
    let layer = FakeObjectLayer::default();
    *layer.body.lock().unwrap() = vec![1, 2, 3];
    let err = GetObject(&ctx(), &layer, GetObjectTarget { bucket: "b", object: "o", startOffset: 0, length: 3, etag: "" }, &mut FailWriter, ObjectOptions::default()).await.unwrap_err();
    assert!(err.to_string().contains("writer closed"), "{err}");
    assert_eq!(layer.closed.load(std::sync::atomic::Ordering::SeqCst), 1, "the reader is released also when the copy fails");
}

#[tokio::test]
async fn get_object_passes_a_layer_error_through() {
    let layer = FakeObjectLayer::default();
    *layer.get_error.lock().unwrap() = Some("object not found".to_string());
    let mut sink: Vec<u8> = Vec::new();
    let err = GetObject(&ctx(), &layer, GetObjectTarget { bucket: "b", object: "missing", startOffset: 0, length: 1, etag: "" }, &mut sink, ObjectOptions::default()).await.unwrap_err();
    assert_eq!(err.to_string(), "object not found");
    assert!(sink.is_empty(), "no partial output when the layer fails");
}
