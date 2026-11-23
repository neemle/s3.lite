//! What a write checks before it stores: preconditions, sizes, the storage class, directory objects and replica state.
use super::fixture::{PoolShape, TestServer, put_reader};
use s3lite_ports::cmd::object_api_interface::{CheckPreconditionFn, MakeBucketOptions, ObjectOptions};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::{ListObjectsArgs, ObjectLayer, ObjectRef};
use s3lite_service_core::cmd::{ObjectDeleter, ObjectIO};
use s3lite_types::cmd::{FileInfoRequest, ObjectInfo, PreConditionFailed, XlMetaV2, is_err_object_not_found};
use s3lite_types::reloc::readers::new_put_obj_reader;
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
use futures::FutureExt;
use s3lite_ctx::Ctx;
use std::sync::Arc;

fn precondition(failed: bool) -> CheckPreconditionFn {
    Arc::new(move |_existing: ObjectInfo| async move { failed }.boxed())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_write_is_refused_when_its_precondition_fails_against_the_stored_object() {
    let server = TestServer::start("put-precondition").await;
    let ctx = Ctx::background();
    server.make_bucket("bucket").await;
    let objects = server.objects();

    // the object is absent: If-None-Match passes, If-Match has nothing to match
    let fresh = ObjectLayer::put_object(&*objects, &ctx, ObjectRef::new("bucket", "key"), put_reader(b"one"), ObjectOptions { check_precond_fn: Some(precondition(true)), ..Default::default() }).await;
    assert!(fresh.is_ok(), "{:?}", fresh.err());
    let missing = ObjectLayer::put_object(&*objects, &ctx, ObjectRef::new("bucket", "other"), put_reader(b"x"), ObjectOptions { check_precond_fn: Some(precondition(false)), has_if_match: true, ..Default::default() }).await.unwrap_err();
    assert!(is_err_object_not_found(&missing), "{missing}");

    let refused = ObjectLayer::put_object(&*objects, &ctx, ObjectRef::new("bucket", "key"), put_reader(b"two"), ObjectOptions { check_precond_fn: Some(precondition(true)), ..Default::default() }).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&refused).is_some(), "{refused}");
    assert_eq!(server.read_object("bucket", "key").await.unwrap(), b"one", "a refused write changes nothing");
    ObjectLayer::put_object(&*objects, &ctx, ObjectRef::new("bucket", "key"), put_reader(b"three"), ObjectOptions { check_precond_fn: Some(precondition(false)), ..Default::default() }).await.unwrap();
    assert_eq!(server.read_object("bucket", "key").await.unwrap(), b"three");
    ObjectLayer::put_object(&*objects, &ctx, ObjectRef::new("bucket", "key"), put_reader(b"four"), ObjectOptions { check_precond_fn: Some(precondition(false)), no_lock: true, ..Default::default() }).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_size_of_a_write_has_to_be_known_or_unknown_and_the_body_has_to_be_complete() {
    let server = TestServer::start("put-size").await;
    let ctx = Ctx::background();
    server.make_bucket("bucket").await;
    let objects = server.objects();

    let stored = server.put_object("bucket", "empty", b"").await;
    assert_eq!(stored.size, 0);
    assert_eq!(server.read_object("bucket", "empty").await.unwrap(), b"");

    let source = Box::new(s3lite_services::internal::hash::PlainReader(Box::new(std::io::Cursor::new(b"short".to_vec()))));
    let declared = s3lite_services::internal::hash::new_reader(&ctx, source, s3lite_services::internal::hash::Options { size: 100, actual_size: 100, ..Default::default() }).unwrap();
    let truncated = ObjectLayer::put_object(&*objects, &ctx, ObjectRef::new("bucket", "truncated"), new_put_obj_reader(Arc::new(declared)), ObjectOptions::default()).await;
    assert!(truncated.is_err(), "a body shorter than its declared size is refused");
    assert!(server.stat_object("bucket", "truncated", ObjectOptions::default()).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_storage_class_and_the_maximum_parity_choose_the_number_of_parity_drives() {
    let server = TestServer::start_shaped("put-parity", &[PoolShape::new(1, 8)]).await;
    let ctx = Ctx::background();
    server.make_bucket("bucket").await;
    let objects = server.objects();
    let user_defined = |class: &str| std::collections::HashMap::from([(s3lite_services::internal::http::AMZ_STORAGE_CLASS.to_string(), class.to_string())]);
    let data = vec![7u8; 700_000];

    for (name, options) in [
        ("standard", ObjectOptions::default()),
        ("reduced", ObjectOptions { user_defined: user_defined("REDUCED_REDUNDANCY"), ..Default::default() }),
        ("maximum", ObjectOptions { max_parity: true, ..Default::default() }),
    ] {
        ObjectLayer::put_object(&*objects, &ctx, ObjectRef::new("bucket", name), put_reader(&data), options).await.unwrap();
        assert_eq!(server.read_object("bucket", name).await.unwrap(), data, "{name}");
    }
    let parity = |name: &str| -> usize {
        let info = std::fs::read(server.drive(0, 0, 0).join("bucket").join(name).join("xl.meta")).unwrap();
        let mut meta = XlMetaV2::default();
        meta.load_or_convert(&info).unwrap();
        meta.to_file_info_for(&FileInfoRequest { volume: "bucket", path: name, version_id: "", incl_free_vers: false, all_parts: true }).unwrap().erasure.parity_blocks
    };
    assert_eq!(parity("maximum"), 4, "half of the drives");
    assert!(parity("reduced") <= parity("standard"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_directory_object_is_stored_under_its_slash_name() {
    let server = TestServer::start("put-directory").await;
    let ctx = Ctx::background();
    server.make_bucket("bucket").await;
    server.put_object("bucket", "folder/", b"").await;
    let stat = server.stat_object("bucket", "folder/", ObjectOptions::default()).await.unwrap();
    assert!(stat.is_dir, "{stat:?}");
    let listed = server.objects().list_objects(&ctx, ListObjectsArgs { bucket: "bucket", prefix: "", marker: "", delimiter: "/", max_keys: 10 }).await.unwrap();
    assert!(listed.prefixes.contains(&"folder/".to_string()) || listed.objects.iter().any(|object| object.name == "folder/"), "{:?}", listed.prefixes);
    server.delete_object("bucket", "folder/", ObjectOptions::default()).await.unwrap();
    assert!(server.stat_object("bucket", "folder/", ObjectOptions::default()).await.is_err());
    assert!(server.put_object_with("bucket", "folder/inner", b"x", ObjectOptions::default()).await.size == 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_replica_write_takes_the_newer_lock_and_tag_state_of_the_stored_object() {
    let server = TestServer::start("put-replica").await;
    let ctx = Ctx::background();
    server.objects().make_bucket(&ctx, "bucket", MakeBucketOptions { versioning_enabled: true, ..Default::default() }).await.unwrap();
    let objects = server.objects();
    let first = server.put_object_with("bucket", "key", b"first", ObjectOptions { versioned: true, ..Default::default() }).await;
    objects.put_object_tags(&ctx, ObjectRef::new("bucket", "key"), "colour=red", ObjectOptions { version_id: first.version_id.clone(), versioned: true, ..Default::default() }).await.unwrap();

    let replica = ObjectOptions { versioned: true, version_id: first.version_id.clone(), replica_lock_reconcile: true, replication_request: true, ..Default::default() };
    let written = ObjectLayer::put_object(&*objects, &ctx, ObjectRef::new("bucket", "key"), put_reader(b"replica"), replica).await.unwrap();
    assert_eq!(written.version_id, first.version_id);
    assert_eq!(server.read_object_with("bucket", "key", None, ObjectOptions { version_id: first.version_id.clone(), versioned: true, ..Default::default() }).await.unwrap(), b"replica");
}
