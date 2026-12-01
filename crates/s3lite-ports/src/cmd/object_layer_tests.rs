mod spy;

use super::object_api_interface::*;
use crate::admin_types;
use crate::ports::locking::RWLocker;
use crate::prelude::Result;
use s3lite_ctx::Ctx;
use s3lite_types::cmd::{CompletePart, ObjectInfo};
use s3lite_types::reloc::erasure::ObjectLockRequest;
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::readers::{PutObjReader, new_put_obj_reader};
use spy::{BUCKET, OBJECT, SpyLayer, SpyLock, request_context};
use std::io::{self, Cursor};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::task::{Context, Poll};
use tokio::io::AsyncWrite;

fn rejected(value: Result<impl Sized>, operation: &str) {
    let error = value.err().expect("the delegate's rejection");
    assert_eq!(error.to_string(), format!("object layer rejected {operation}"));
}

fn options() -> ObjectOptions {
    ObjectOptions::default()
}

fn copy() -> CopySpec<'static> {
    CopySpec {
        src_bucket: BUCKET,
        src_object: OBJECT,
        dst_bucket: "restored",
        dst_object: OBJECT,
        src_info: ObjectInfo { name: OBJECT.into(), ..Default::default() },
        src_opts: options(),
        dst_opts: options(),
    }
}

fn data(ctx: &Ctx) -> PutObjReader {
    use s3lite_hash::internal::hash::{Options, PlainReader, new_reader};
    let bytes = b"archive data";
    let size = bytes.len() as i64;
    let opts = Options { size, actual_size: size, ..Default::default() };
    let source = PlainReader(Box::new(Cursor::new(bytes.as_slice())));
    let hashed = new_reader(ctx, Box::new(source), opts).unwrap();
    new_put_obj_reader(Arc::new(hashed))
}

async fn lifecycle_forwards(layer: &dyn ObjectLayer, ctx: &Ctx) {
    assert!(layer.as_any().is::<SpyLayer>());
    assert_eq!(layer.sys_dirs().meta(), ".adapter.sys");
    assert!(Arc::ptr_eq(&layer.new_ns_lock(BUCKET, &[OBJECT]), &layer.new_object_ns_lock(BUCKET, OBJECT)));
    let requests = [ObjectLockRequest { bucket: BUCKET.into(), object: OBJECT.into(), write: true }];
    rejected(layer.lock_objects(ctx, &requests).await, "lock_objects");
    rejected(layer.prepare_copy_object(ctx, copy()).await, "prepare_copy_object");
    rejected(layer.shutdown(ctx).await, "shutdown");
    let (progress, _updates) = tokio::sync::mpsc::channel(1);
    rejected(layer.ns_scanner(ctx, progress, 7, Default::default()).await, "ns_scanner");
    assert!(layer.legacy());
    assert_eq!(layer.backend_info().drives_per_set, [4, 8]);
    assert_eq!(layer.storage_info(ctx, true).await.backend.drives_per_set, [4, 8]);
    assert_eq!(layer.local_storage_info(ctx, false).await.backend.drives_per_set, [4]);
    assert_eq!(layer.get_disks(0, 1).err().unwrap().to_string(), "set has no available disks");
    assert_eq!(layer.set_drive_counts(), [4, 8]);
}

async fn bucket_calls_forward(layer: &dyn ObjectLayer, ctx: &Ctx) {
    rejected(layer.make_bucket(ctx, BUCKET, Default::default()).await, "make_bucket");
    rejected(layer.get_bucket_info(ctx, BUCKET, Default::default()).await, "get_bucket_info");
    rejected(layer.list_buckets(ctx, Default::default()).await, "list_buckets");
    rejected(layer.delete_bucket(ctx, BUCKET, Default::default()).await, "delete_bucket");
    let first = ListObjectsArgs { bucket: BUCKET, prefix: "archive", marker: "", delimiter: "/", max_keys: 20 };
    rejected(layer.list_objects(ctx, first).await, "list_objects");
    let second = ListObjectsV2Args {
        bucket: BUCKET,
        prefix: "archive",
        continuation_token: "",
        delimiter: "/",
        max_keys: 20,
        fetch_owner: true,
        start_after: "",
    };
    rejected(layer.list_objects_v2(ctx, second).await, "list_objects_v2");
    let versions = ListVersionsArgs {
        bucket: BUCKET,
        prefix: "archive",
        marker: "",
        version_marker: "",
        delimiter: "/",
        max_keys: 20,
    };
    rejected(layer.list_object_versions(ctx, versions).await, "list_object_versions");
    let (results, _receiver) = tokio::sync::mpsc::channel(1);
    rejected(layer.walk(ctx, BucketPrefix::new(BUCKET, "archive"), results, Default::default()).await, "walk");
}

async fn object_calls_forward(layer: &dyn ObjectLayer, ctx: &Ctx) {
    let object = ObjectRef::new(BUCKET, OBJECT);
    let headers = ReadRequest { rs: None, headers: Default::default() };
    let mut opened = layer.get_object_n_info(ctx, object, headers, options()).await.unwrap();
    assert_eq!(opened.obj_info.name, OBJECT);
    opened.close().unwrap();
    rejected(layer.get_object_info(ctx, BUCKET, OBJECT, options()).await, "get_object_info");
    rejected(layer.put_object(ctx, object, data(ctx), options()).await, "put_object");
    rejected(layer.copy_object(ctx, copy()).await, "copy_object");
    rejected(layer.delete_object(ctx, BUCKET, OBJECT, options()).await, "delete_object");
    let mut item = s3lite_types::reloc::usage::ObjectToDelete::default();
    item.object_name = OBJECT.into();
    let (removed, failures) = layer.delete_objects(ctx, BUCKET, vec![item], options()).await;
    assert!(removed.is_empty());
    let error = failures[0].as_ref().unwrap();
    assert_eq!(error.to_string(), "object layer rejected delete_objects");
    rejected(layer.transition_object(ctx, BUCKET, OBJECT, options()).await, "transition_object");
    rejected(layer.restore_transitioned_object(ctx, BUCKET, OBJECT, options()).await, "restore_transitioned_object");
    let target = ObjectInfo { name: OBJECT.into(), ..Default::default() };
    rejected(layer.restore_request(ctx, object, options(), target).await, "restore_request");
}

async fn multipart_calls_forward(layer: &dyn ObjectLayer, ctx: &Ctx) {
    let uploads = ListUploadsArgs {
        bucket: BUCKET,
        prefix: "archive",
        key_marker: "",
        upload_id_marker: "",
        delimiter: "/",
        max_uploads: 20,
    };
    rejected(layer.list_multipart_uploads(ctx, uploads).await, "list_multipart_uploads");
    rejected(layer.new_multipart_upload(ctx, BUCKET, OBJECT, options()).await, "new_multipart_upload");
    let upload = UploadRef::new(BUCKET, OBJECT, "upload-7");
    let spec = CopyPartSpec { copy: copy(), upload_id: upload.upload_id, part_id: 1, start_offset: 0, length: 12 };
    rejected(layer.copy_object_part(ctx, spec).await, "copy_object_part");
    let part = PartRef { upload, part_id: 1 };
    rejected(layer.put_object_part(ctx, part, data(ctx), options()).await, "put_object_part");
    rejected(layer.get_multipart_info(ctx, upload, options()).await, "get_multipart_info");
    let page = PartsPage { part_number_marker: 0, max_parts: 20 };
    rejected(layer.list_object_parts(ctx, upload, page, options()).await, "list_object_parts");
    rejected(layer.abort_multipart_upload(ctx, upload, options()).await, "abort_multipart_upload");
    let etag = "8d0d7b6c5a70d23023f1dabc01b6197a".into();
    let completed = CompletePart { part_number: 1, e_tag: etag, size: 12, ..Default::default() };
    rejected(
        layer.complete_multipart_upload(ctx, upload, vec![completed], options()).await,
        "complete_multipart_upload",
    );
}

async fn heal_calls_forward(layer: &dyn ObjectLayer, ctx: &Ctx) {
    let heal = admin_types::HealOpts::default;
    let object = ObjectRef::new(BUCKET, OBJECT);
    rejected(layer.heal_format(ctx, true).await, "heal_format");
    rejected(layer.heal_bucket(ctx, BUCKET, heal()).await, "heal_bucket");
    let (entry, error) = layer.heal_object(ctx, object, "null", heal()).await;
    assert_eq!((entry.bucket.as_str(), entry.object.as_str()), (BUCKET, OBJECT));
    assert_eq!(error.unwrap().to_string(), "object layer rejected heal_object");
    let callback = Arc::new(|_, _, _, _| Box::pin(async { Ok(()) }) as futures::future::BoxFuture<'static, Result<()>>);
    rejected(layer.heal_objects(ctx, BucketPrefix::new(BUCKET, "archive"), heal(), callback).await, "heal_objects");
    rejected(layer.check_abandoned_parts(ctx, BUCKET, OBJECT, heal()).await, "check_abandoned_parts");
    assert!(layer.health(ctx, Default::default()).await.healthy_read);
}

async fn metadata_calls_forward(layer: &dyn ObjectLayer, ctx: &Ctx) {
    let object = ObjectRef::new(BUCKET, OBJECT);
    rejected(layer.put_object_metadata(ctx, BUCKET, OBJECT, options()).await, "put_object_metadata");
    rejected(layer.decom_tiered_object(ctx, object, Default::default(), options()).await, "decom_tiered_object");
    rejected(layer.put_object_tags(ctx, object, "retention=archive", options()).await, "put_object_tags");
    rejected(layer.get_object_tags(ctx, BUCKET, OBJECT, options()).await, "get_object_tags");
    rejected(layer.delete_object_tags(ctx, BUCKET, OBJECT, options()).await, "delete_object_tags");
}

#[tokio::test]
async fn shared_and_borrowed_object_layers_keep_behavior_across_the_entire_port() {
    let store: Arc<dyn ObjectLayer> = Arc::new(SpyLayer::new());
    let borrowed: &dyn ObjectLayer = &*store;
    let ctx = request_context();
    for layer in [&store as &dyn ObjectLayer, &borrowed as &dyn ObjectLayer] {
        lifecycle_forwards(layer, &ctx).await;
        bucket_calls_forward(layer, &ctx).await;
        object_calls_forward(layer, &ctx).await;
        multipart_calls_forward(layer, &ctx).await;
        heal_calls_forward(layer, &ctx).await;
        metadata_calls_forward(layer, &ctx).await;
    }
}

#[test]
fn a_restore_owner_cancels_its_context_and_releases_the_version_lock_once() {
    let locker = Arc::new(SpyLock::default());
    let port: Arc<dyn RWLocker> = locker.clone();
    let cancel = Ctx::background().child();
    let owner = Arc::new(super::RestoreOwner::new(port, LockContext::default(), cancel.clone(), cancel.clone()));
    let transition = TransitionOptions { owner: Some(owner.clone()), ..Default::default() };
    assert!(!transition.is_zero());
    owner.release();
    owner.release();
    assert!(cancel.is_cancelled());
    assert_eq!(locker.releases.load(Ordering::SeqCst), 1);
}

fn target<'a>(object: &'a str, etag: &'a str) -> GetObjectTarget<'a> {
    GetObjectTarget { bucket: BUCKET, object, start_offset: 0, length: 12, etag }
}

#[tokio::test]
async fn the_read_adapter_transfers_and_closes_the_object_and_passes_the_etag() {
    let store = SpyLayer::new();
    let mut output = Vec::new();
    get_object(&request_context(), &store, target(OBJECT, "\"etag1\""), &mut output, options()).await.unwrap();
    assert_eq!(output, b"archive data");
    let headers = store.last_headers.lock().take().unwrap();
    assert_eq!(headers[http::header::ETAG], "\"etag1\"");
    assert_eq!(store.close_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn the_read_adapter_closes_on_read_or_write_failure_and_returns_the_original_error() {
    let store = SpyLayer::new();
    let ctx = request_context();
    let reset = get_object(&ctx, &store, target("interrupted.tar", ""), &mut Vec::new(), options()).await.unwrap_err();
    assert_eq!(reset.downcast_ref::<io::Error>().unwrap().kind(), io::ErrorKind::ConnectionReset);
    let broken =
        get_object(&ctx, &store, target(OBJECT, "invalid\netag"), &mut BrokenWriter, options()).await.unwrap_err();
    assert_eq!(broken.downcast_ref::<io::Error>().unwrap().kind(), io::ErrorKind::BrokenPipe);
    assert!(!store.last_headers.lock().as_ref().unwrap().contains_key(http::header::ETAG));
    let missing = get_object(&ctx, &store, target("missing.tar", ""), &mut Vec::new(), options()).await;
    rejected(missing, "get_object_n_info");
    assert_eq!(store.close_calls.load(Ordering::SeqCst), 2);
}

struct BrokenWriter;

impl AsyncWrite for BrokenWriter {
    fn poll_write(self: Pin<&mut Self>, _: &mut Context<'_>, _: &[u8]) -> Poll<io::Result<usize>> {
        Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}
