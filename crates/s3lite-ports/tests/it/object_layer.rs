//! The `ObjectLayer` contract through the blanket forwarding impls (`Arc<T>`, `&T`) and the `GetObject` adapter.
use anyhow::anyhow;
use crate::common::{FakeObjectLayer, ctx, unsupported};
use s3lite_ports::ports::iam::IAMStorageAPI;
use s3lite_ports::ports::storage::StorageAPI;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ports::cmd::object_api_interface::{
    BucketOptions, DeleteBucketOptions, get_object, GetObjectTarget, MakeBucketOptions, ObjectOptions, WalkOptions,
};
use s3lite_ports::ports::object::{
    BucketPrefix, CopyPartSpec, CopySpec, ListObjectsArgs, ListObjectsV2Args, ListUploadsArgs, ListVersionsArgs, ObjectLayer, ObjectRef, PartRef, PartsPage,
    ReadRequest, UploadRef,
};
use s3lite_admin_types as admin_types;
use s3lite_types::reloc::erasure::HealObjectFn;
use s3lite_types::reloc::readers::PutObjReader;
use std::sync::Arc;

async fn exercise_buckets<L: ObjectLayer + ?Sized>(value: &L, out: &mut Vec<String>) {
    let test_ctx = ctx();
    value.make_bucket(&test_ctx, "photos", MakeBucketOptions { lock_enabled: true, ..Default::default() }).await.unwrap();
    out.push(format!("info={}", value.get_bucket_info(&test_ctx, "photos", BucketOptions::default()).await.unwrap().name));
    out.push(format!("missing={}", value.get_bucket_info(&test_ctx, "nope", BucketOptions { deleted: true, ..Default::default() }).await.unwrap_err()));
    out.push(format!("buckets={}", value.list_buckets(&test_ctx, BucketOptions::default()).await.unwrap().len()));
}

async fn exercise_object_calls<L: ObjectLayer + ?Sized>(value: &L, out: &mut Vec<String>) {
    let test_ctx = ctx();
    let object_info = value
        .get_object_info(&test_ctx, "photos", "a.jpg", ObjectOptions { version_id: "v1".to_string(), ..Default::default() })
        .await
        .unwrap();
    out.push(format!("object={}/{}", object_info.bucket, object_info.name));
    let del = value.delete_object(&test_ctx, "photos", "a.jpg", ObjectOptions { versioned: true, ..Default::default() }).await.unwrap();
    out.push(format!("delete_marker={}", del.delete_marker));
    let (deleted, errs) = value.delete_objects(&test_ctx, "photos", vec![Default::default(), Default::default()], ObjectOptions::default()).await;
    out.push(format!("deleted={} errs={}", deleted.len(), errs.iter().filter(|entry| entry.is_some()).count()));
}

async fn exercise_infrastructure<L: ObjectLayer + ?Sized>(value: &L, out: &mut Vec<String>) {
    let test_ctx = ctx();
    out.push(format!("legacy={} counts={:?} disks={}", value.legacy(), value.set_drive_counts(), value.get_disks(1, 2).unwrap().len()));
    let _ = value.backend_info();
    let _ = value.storage_info(&test_ctx, true).await;
    let _ = value.local_storage_info(&test_ctx, false).await;
    let (item, error) = value.heal_object(&test_ctx, ObjectRef::new("photos", "a.jpg"), "v1", Default::default()).await;
    out.push(format!("heal={}/{} err={}", item.bucket, item.object, error.unwrap()));
    let _ = value.health(&test_ctx, Default::default()).await;
    let _lock = value.new_ns_lock("photos", &["x", "y"]);
    let _lock = value.new_object_ns_lock("photos", "a.jpg");
    value.delete_bucket(&test_ctx, "photos", DeleteBucketOptions { force: true, ..Default::default() }).await.unwrap();
}

/// Drives a fixed sequence of calls through whatever `ObjectLayer` it is given and returns what came back.
async fn exercise<L: ObjectLayer + ?Sized>(value: &L) -> Vec<String> {
    let test_ctx = ctx();
    let mut out = Vec::new();
    exercise_buckets(value, &mut out).await;
    exercise_object_calls(value, &mut out).await;
    exercise_infrastructure(value, &mut out).await;
    // a method the double does not implement must surface its error through every layer of forwarding
    let unsupported = value
        .list_objects(&test_ctx, ListObjectsArgs { bucket: "photos", prefix: "", marker: "", delimiter: "/", max_keys: 10 })
        .await
        .err()
        .map(|entry| entry.to_string());
    out.push(format!("unsupported={}", unsupported.unwrap()));
    value.shutdown(&test_ctx).await.unwrap();
    out.extend(exercise_remaining(value).await);
    out
}

fn outcome<T>(name: &str, result: anyhow::Result<T>) -> String {
    match result {
        Ok(_) => format!("{name}: ok"),
        Err(error) => format!("{name}: {error}"),
    }
}

fn copy_spec() -> CopySpec<'static> {
    CopySpec {
        src_bucket: "src",
        src_object: "a",
        dst_bucket: "dst",
        dst_object: "b",
        src_info: Default::default(),
        src_opts: ObjectOptions::default(),
        dst_opts: ObjectOptions::default(),
    }
}

fn put_reader() -> PutObjReader {
    PutObjReader { reader: None, raw_reader: None, checksum_reader: None, seal_md5_fn: None }
}

/// Calls every method of the port that `exercise` leaves out. The double answers them with `unsupported`, so what
/// comes back is the proof that the call reached the inner layer and its answer travelled back unchanged.
async fn exercise_remaining<L: ObjectLayer + ?Sized>(value: &L) -> Vec<String> {
    let mut out = Vec::new();
    remaining_listing(value, &mut out).await;
    remaining_object_calls(value, &mut out).await;
    remaining_multipart(value, &mut out).await;
    remaining_heal(value, &mut out).await;
    remaining_metadata(value, &mut out).await;
    out
}

async fn remaining_listing<L: ObjectLayer + ?Sized>(value: &L, out: &mut Vec<String>) {
    let test_ctx = ctx();
    out.push(outcome("lock_objects", value.lock_objects(&test_ctx, &[]).await));
    out.push(outcome("prepare_copy_object", value.prepare_copy_object(&test_ctx, copy_spec()).await));
    let (updates, _updates_rx) = tokio::sync::mpsc::channel(1);
    out.push(outcome("ns_scanner", value.ns_scanner(&test_ctx, updates, 1, admin_types::HealScanMode(0)).await));
    let (results, _results_rx) = tokio::sync::mpsc::channel(1);
    out.push(outcome("walk", value.walk(&test_ctx, BucketPrefix::new("photos", ""), results, WalkOptions::default()).await));
    out.push(outcome("list_objects_v2", value.list_objects_v2(&test_ctx, ListObjectsV2Args { bucket: "photos", prefix: "", continuation_token: "", delimiter: "/", max_keys: 10, fetch_owner: false, start_after: "" }).await));
    out.push(outcome("list_object_versions", value.list_object_versions(&test_ctx, ListVersionsArgs { bucket: "photos", prefix: "", marker: "", version_marker: "", delimiter: "/", max_keys: 10 }).await));
}

async fn remaining_object_calls<L: ObjectLayer + ?Sized>(value: &L, out: &mut Vec<String>) {
    let test_ctx = ctx();
    let opts = ObjectOptions::default;
    let object = ObjectRef::new("photos", "a.jpg");
    out.push(outcome("get_object_n_info", value.get_object_n_info(&test_ctx, object, ReadRequest { rs: None, headers: ::http::HeaderMap::new() }, opts()).await));
    out.push(outcome("put_object", value.put_object(&test_ctx, object, put_reader(), opts()).await));
    out.push(outcome("copy_object", value.copy_object(&test_ctx, copy_spec()).await));
    out.push(outcome("transition_object", value.transition_object(&test_ctx, "photos", "a.jpg", opts()).await));
    out.push(outcome("restore_transitioned_object", value.restore_transitioned_object(&test_ctx, "photos", "a.jpg", opts()).await));
    out.push(outcome("restore_request", value.restore_request(&test_ctx, object, opts(), Default::default()).await));
}

async fn remaining_multipart<L: ObjectLayer + ?Sized>(value: &L, out: &mut Vec<String>) {
    let test_ctx = ctx();
    let opts = ObjectOptions::default;
    let upload = UploadRef::new("photos", "a.jpg", "up-1");
    out.push(outcome("list_multipart_uploads", value.list_multipart_uploads(&test_ctx, ListUploadsArgs { bucket: "photos", prefix: "", key_marker: "", upload_id_marker: "", delimiter: "", max_uploads: 10 }).await));
    out.push(outcome("new_multipart_upload", value.new_multipart_upload(&test_ctx, "photos", "a.jpg", opts()).await));
    out.push(outcome("copy_object_part", value.copy_object_part(&test_ctx, CopyPartSpec { copy: copy_spec(), upload_id: "up-1", part_id: 1, start_offset: 0, length: 1 }).await));
    out.push(outcome("put_object_part", value.put_object_part(&test_ctx, PartRef { upload, part_id: 1 }, put_reader(), opts()).await));
    out.push(outcome("get_multipart_info", value.get_multipart_info(&test_ctx, upload, opts()).await));
    out.push(outcome("list_object_parts", value.list_object_parts(&test_ctx, upload, PartsPage { part_number_marker: 0, max_parts: 10 }, opts()).await));
    out.push(outcome("abort_multipart_upload", value.abort_multipart_upload(&test_ctx, upload, opts()).await));
    out.push(outcome("complete_multipart_upload", value.complete_multipart_upload(&test_ctx, upload, vec![Default::default()], opts()).await));
}

async fn remaining_heal<L: ObjectLayer + ?Sized>(value: &L, out: &mut Vec<String>) {
    let test_ctx = ctx();
    out.push(outcome("heal_format", value.heal_format(&test_ctx, true).await));
    out.push(outcome("heal_bucket", value.heal_bucket(&test_ctx, "photos", Default::default()).await));
    let heal_object: HealObjectFn = Arc::new(|_, _, _, _| Box::pin(async { Ok(()) }));
    out.push(outcome("heal_objects", value.heal_objects(&test_ctx, BucketPrefix::new("photos", ""), Default::default(), heal_object).await));
    out.push(outcome("check_abandoned_parts", value.check_abandoned_parts(&test_ctx, "photos", "a.jpg", Default::default()).await));
}

async fn remaining_metadata<L: ObjectLayer + ?Sized>(value: &L, out: &mut Vec<String>) {
    let test_ctx = ctx();
    let opts = ObjectOptions::default;
    let object = ObjectRef::new("photos", "a.jpg");
    out.push(outcome("put_object_metadata", value.put_object_metadata(&test_ctx, "photos", "a.jpg", opts()).await));
    out.push(outcome("decom_tiered_object", value.decom_tiered_object(&test_ctx, object, Default::default(), opts()).await));
    out.push(outcome("put_object_tags", value.put_object_tags(&test_ctx, object, "k=v", opts()).await));
    out.push(outcome("get_object_tags", value.get_object_tags(&test_ctx, "photos", "a.jpg", opts()).await));
    out.push(outcome("delete_object_tags", value.delete_object_tags(&test_ctx, "photos", "a.jpg", opts()).await));
    out.push(format!("sys_dirs={}", value.sys_dirs().meta()));
    out.push(format!("as_any_is_the_fake={}", value.as_any().is::<FakeObjectLayer>()));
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
    assert!(calls.contains(&"Shutdown".to_string()));
    assert!(direct_out.contains(&"delete_marker=true".to_string()));
    assert!(direct_out.contains(&"deleted=2 errs=0".to_string()));
    assert!(direct_out.iter().any(|item| item.starts_with("unsupported=fake: ListObjects")));
}

#[tokio::test]
async fn the_options_reach_the_layer_unchanged_through_the_forwarders() {
    let arc = Arc::new(FakeObjectLayer::default());
    let options = ObjectOptions { version_id: "v9".to_string(), no_lock: true, part_number: 4, ..Default::default() };
    <Arc<FakeObjectLayer> as ObjectLayer>::get_object_info(&arc, &ctx(), "b", "o", options).await.unwrap();
    let seen = arc.last_opts.lock().unwrap().clone().unwrap();
    assert_eq!((seen.version_id.as_str(), seen.no_lock, seen.part_number), ("v9", true, 4));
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
    get_object(&ctx(), &layer, GetObjectTarget { bucket: "photos", object: "a.jpg", start_offset: 5, length: 10, etag: "\"abc\"" }, &mut sink, ObjectOptions::default()).await.unwrap();
    assert_eq!(sink, body, "the double ignores the range, so the whole body arrives, in order");
    // the adapter asks for [start, start+length) and passes the ETag header
    assert_eq!(layer.calls(), vec!["GetObjectNInfo photos/a.jpg etag=\"abc\" range=5-15".to_string()]);
    assert_eq!(layer.closed.load(std::sync::atomic::Ordering::SeqCst), 1, "the reader (and its lock) is released exactly once");

    // without an ETag no precondition header is sent
    let layer = FakeObjectLayer::default();
    let mut sink: Vec<u8> = Vec::new();
    get_object(&ctx(), &layer, GetObjectTarget { bucket: "b", object: "o", start_offset: 0, length: 0, etag: "" }, &mut sink, ObjectOptions::default()).await.unwrap();
    assert_eq!(layer.calls(), vec!["GetObjectNInfo b/o etag= range=0-0".to_string()]);
    assert!(sink.is_empty());
}

#[tokio::test]
async fn get_object_reports_a_failing_writer() {
    let layer = FakeObjectLayer::default();
    *layer.body.lock().unwrap() = vec![1, 2, 3];
    let error = get_object(&ctx(), &layer, GetObjectTarget { bucket: "b", object: "o", start_offset: 0, length: 3, etag: "" }, &mut FailWriter, ObjectOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("writer closed"), "{error}");
    assert_eq!(layer.closed.load(std::sync::atomic::Ordering::SeqCst), 1, "the reader is released also when the copy fails");
}

#[tokio::test]
async fn get_object_passes_a_layer_error_through() {
    let layer = FakeObjectLayer::default();
    *layer.get_error.lock().unwrap() = Some("object not found".to_string());
    let mut sink: Vec<u8> = Vec::new();
    let error = get_object(&ctx(), &layer, GetObjectTarget { bucket: "b", object: "missing", start_offset: 0, length: 1, etag: "" }, &mut sink, ObjectOptions::default()).await.unwrap_err();
    assert_eq!(error.to_string(), "object not found");
    assert!(sink.is_empty(), "no partial output when the layer fails");
}

#[tokio::test]
async fn get_object_reports_a_reader_that_fails_and_still_releases_it() {
    let layer = FakeObjectLayer::default();
    layer.read_fails.store(true, std::sync::atomic::Ordering::SeqCst);
    let mut sink: Vec<u8> = Vec::new();
    let error = get_object(&ctx(), &layer, GetObjectTarget { bucket: "b", object: "o", start_offset: 0, length: 3, etag: "" }, &mut sink, ObjectOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("disk read failed"), "{error}");
    assert_eq!(layer.closed.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[tokio::test]
async fn an_etag_that_is_no_header_value_is_left_out_of_the_request() {
    let layer = FakeObjectLayer::default();
    let mut sink: Vec<u8> = Vec::new();
    get_object(&ctx(), &layer, GetObjectTarget { bucket: "b", object: "o", start_offset: 0, length: 0, etag: "line
break" }, &mut sink, ObjectOptions::default()).await.unwrap();
    assert_eq!(layer.calls(), vec!["GetObjectNInfo b/o etag= range=0-0".to_string()]);
}

#[test]
fn the_retention_bypass_callback_is_kept_in_the_options() {
    let mut options = ObjectOptions::default();
    assert!(options.eval_retention_bypass_fn.is_none());
    options.set_eval_retention_bypass_fn(Arc::new(|_, _| Box::pin(async { Ok(()) })));
    assert!(options.eval_retention_bypass_fn.is_some());
}
