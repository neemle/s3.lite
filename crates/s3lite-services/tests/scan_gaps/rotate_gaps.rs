//! The rewrite of an object by a key rotation: what it keeps of the object, the versions it does not touch, and the pools it
//! leaves alone while a move empties them.
use anyhow::Result;
use s3lite_batch::batch_authz::{BatchJobSubmitter, new_batch_job_submitter_with};
use s3lite_batch::batch_policy_port::BatchPolicySnapshotHandle;
use s3lite_batch::batch_retry::BatchActor;
use s3lite_batch::batch_rotate::{
    BatchJobKeyRotateEncryption, BatchJobKeyRotateV1, ErrBatchRotateMovingError, SSES3,
    batch_authoritative_version, batch_rotate_read,
};
use s3lite_iam::AuthPorts;
use s3lite_ilm::ExpiryOp;
use s3lite_pools::erasure_server_pool::ErasureServerPools;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::iam::IAMStorageAPI;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef};
use s3lite_replication::bucket_replication::ReplicationWorkerOperation;
use s3lite_s3client::pkg::credentials;
use s3lite_service_core::cmd::{AuthCtx, ObjectIO, pools, set_encryption_metadata};
use s3lite_service_core::cmd::auth_types::ReqHead;
use s3lite_service_core::cmd::hub_ports::{BatchRotatePools, KmsAccess, PoolDecommissionControl};
use s3lite_service_core::cmd::pools_types::{PoolDecommissionInfo, PoolStatus};
use s3lite_types::cmd::ObjectInfo;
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
use s3lite_services::internal::auth;
use s3lite_services::internal::bucket::replication;
use s3lite_services::internal::{crypto, kms};
use s3lite_testkit::drive_faults::{DriveHook, Op, Rule};
use s3lite_testkit::services_server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer, reader_of};
use std::collections::HashMap;
use std::sync::Arc;

const KEY_ID: &str = "key-1";
const BUCKET: &str = "bucket";

fn install_kms(server: &TestServer) {
    let builtin = kms::new_builtin(KEY_ID, &[7u8; 32]).expect("builtin kms");
    server.app.cells.cfg.kms.svc_set(Some(Arc::new(*builtin)));
}

fn rotation() -> BatchJobKeyRotateV1 {
    BatchJobKeyRotateV1 {
        api_version: "v1".into(),
        bucket: BUCKET.into(),
        encryption: BatchJobKeyRotateEncryption { type_: SSES3, key: String::new(), context: String::new() },
        ..Default::default()
    }
}

fn root_submitter(server: &TestServer) -> BatchJobSubmitter {
    let credentials = auth::Credentials { access_key: ROOT_ACCESS_KEY.into(), secret_key: ROOT_SECRET_KEY.into(), ..Default::default() };
    new_batch_job_submitter_with(&AuthCtx::of(server.app), &credentials).expect("submitter")
}

/// The metadata of an object that is encrypted with SSE-S3.
async fn sealed_metadata(server: &TestServer, object: &str) -> HashMap<String, String> {
    let mut headers = ::http::HeaderMap::new();
    headers.insert(::http::header::HOST, "127.0.0.1:9000".parse().unwrap());
    headers.insert(::http::HeaderName::from_static("x-amz-server-side-encryption"), "AES256".parse().unwrap());
    let head = ReqHead::new(&::http::Method::PUT, &"/bucket/key".parse::<::http::Uri>().unwrap(), &headers, "10.0.0.1:1234", false);
    let mut metadata = HashMap::new();
    set_encryption_metadata(server.app.host_ports(), &head, BUCKET, object, &mut metadata).await.expect("sealed metadata");
    metadata
}

async fn info_of(objects: &Arc<dyn ObjectLayer>, object: &str) -> ObjectInfo {
    objects.get_object_info(&Ctx::background(), BUCKET, object, ObjectOptions::default()).await.expect("object")
}

async fn rotate(server: &TestServer, object: &str) -> Result<()> {
    let objects = server.objects();
    let info = info_of(&objects, object).await;
    let submitter = root_submitter(server);
    rotation().key_rotate(&Ctx::background(), &*objects, info, BatchActor { app: server.app, sub: &submitter }).await
}

fn sealed_key(info: &ObjectInfo) -> Option<String> {
    info.user_defined.get(crypto::META_SEALED_KEY_S3).cloned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rotation_keeps_the_tags_and_the_expiry_of_the_object() {
    let server = TestServer::start("gaps-rotate-keeps").await;
    install_kms(&server);
    server.make_bucket(BUCKET).await;
    let mut metadata = sealed_metadata(&server, "tagged").await;
    metadata.insert("X-Amz-Tagging".into(), "team=blue".into());
    metadata.insert("expires".into(), "Wed, 01 Jan 2031 00:00:00 GMT".into());
    server.put_object_with(BUCKET, "tagged", b"data", ObjectOptions { user_defined: metadata, ..Default::default() }).await;
    let before = info_of(&server.objects(), "tagged").await;
    assert_eq!(before.user_tags, "team=blue");

    rotate(&server, "tagged").await.expect("the rotation");

    let after = info_of(&server.objects(), "tagged").await;
    assert_ne!(sealed_key(&before), sealed_key(&after), "the object key is sealed again");
    assert_eq!(after.user_tags, "team=blue", "the rewrite does not drop the tags");
    assert_eq!(after.expires, before.expires, "nor the expiry");
    assert!(!after.expires.is_zero());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_whose_purge_is_still_pending_is_not_rotated() {
    let server = TestServer::start("gaps-rotate-purge").await;
    install_kms(&server);
    server.make_bucket(BUCKET).await;
    let objects = server.objects();
    let submitter = root_submitter(&server);
    // not even encrypted: it is gone for all purposes and nothing is asked of it
    let purged = ObjectInfo { name: "purged".into(), version_purge_status: replication::VERSION_PURGE_PENDING.clone(), ..Default::default() };
    rotation().key_rotate(&Ctx::background(), &*objects, purged, BatchActor { app: server.app, sub: &submitter }).await.expect("nothing to rotate");
}

fn mark_pool_as_decommissioned(objects: &Arc<dyn ObjectLayer>, pool: usize, decommissioned: bool) {
    let pools = objects.as_any().downcast_ref::<ErasureServerPools>().expect("erasure server pools");
    let mut meta = pools.pool_meta.write();
    while meta.pools.len() <= pool {
        meta.pools.push(PoolStatus::default());
    }
    meta.pools[pool].decommission = decommissioned.then(PoolDecommissionInfo::default);
}

async fn put_sealed_in_first_pool(server: &TestServer, object: &str) {
    let objects = server.objects();
    let pools = objects.as_any().downcast_ref::<ErasureServerPools>().expect("erasure server pools");
    let metadata = sealed_metadata(server, object).await;
    let mut reader = reader_of(b"data of the object");
    pools.server_pools[0].put_object(ObjectRef::new(BUCKET, object), &mut reader, ObjectOptions { user_defined: metadata, ..Default::default() }).await.expect("object in the first pool");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_in_a_pool_that_is_being_moved_is_left_to_a_later_run() {
    let server = TestServer::start_pools("gaps-rotate-moving", 2).await;
    install_kms(&server);
    server.make_bucket(BUCKET).await;
    put_sealed_in_first_pool(&server, "secret").await;
    let objects = server.objects();
    let before = info_of(&objects, "secret").await;

    mark_pool_as_decommissioned(&objects, 0, true);
    let failure = rotate(&server, "secret").await.expect_err("the pool is emptied by a decommission");
    assert!(s3lite_errkit::find::<_, ErrBatchRotateMovingError>(&failure).is_some(), "{failure:#}");
    assert_eq!(sealed_key(&info_of(&objects, "secret").await), sealed_key(&before), "the version is as it was");

    mark_pool_as_decommissioned(&objects, 0, false);
    rotate(&server, "secret").await.expect("the rotation once the move is over");
    assert_ne!(sealed_key(&info_of(&objects, "secret").await), sealed_key(&before));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_that_starts_after_the_read_of_the_version_stops_the_rewrite() {
    let (server, faults) = TestServer::start_faulty_pools("gaps-rotate-moving-late", 2).await;
    install_kms(&server);
    server.make_bucket(BUCKET).await;
    put_sealed_in_first_pool(&server, "probe").await;
    put_sealed_in_first_pool(&server, "secret").await;
    let objects = server.objects();
    let ctx = Ctx::background();

    // the reads of metadata the rotation makes before it asks again, with the lock held, which is where it decides
    let reads = |op: Op| faults.calls(op);
    let (xl_started, version_started) = (reads(Op::ReadXl), reads(Op::ReadVersion));
    info_of(&objects, "probe").await;
    let (read, _) = batch_rotate_read(server.app.infra.pools.clone().as_deref().map(|pools| pools as &dyn BatchRotatePools), &ctx, &*objects, BUCKET, "probe", ObjectOptions::default()).await.expect("the read");
    let (xl_before_check, version_before_check) = (reads(Op::ReadXl) - xl_started, reads(Op::ReadVersion) - version_started);
    let (xl_at_check, version_at_check) = (reads(Op::ReadXl), reads(Op::ReadVersion));
    batch_authoritative_version(server.app.infra.pools.clone().as_deref().map(|pools| pools as &dyn BatchRotatePools), &ctx, BUCKET, "probe", read).await.expect("the check");
    // the op of the first read of the check, and how many reads of it come before
    let (op, before_the_check) = if reads(Op::ReadVersion) > version_at_check {
        (Op::ReadVersion, version_before_check)
    } else {
        assert!(reads(Op::ReadXl) > xl_at_check, "the check reads the version again");
        (Op::ReadXl, xl_before_check)
    };

    let before = info_of(&objects, "secret").await;
    let moved = objects.clone();
    let hook: DriveHook = Arc::new(move |_drive| {
        let objects = moved.clone();
        async move { mark_pool_as_decommissioned(&objects, 0, true) }.boxed()
    });
    // the pool begins to be emptied at the first read of the check, on whichever drive it is made
    faults.inject(Rule { drive: None, ..Rule::observing(op, 0, hook) }.after(before_the_check));

    let failure = rotate(&server, "secret").await.expect_err("the pool began to be emptied while the version was read");
    assert!(s3lite_errkit::find::<_, ErrBatchRotateMovingError>(&failure).is_some(), "{failure:#}");
    assert_eq!(sealed_key(&info_of(&objects, "secret").await), sealed_key(&before));
}
