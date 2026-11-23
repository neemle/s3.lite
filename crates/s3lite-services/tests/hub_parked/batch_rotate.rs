//! The rewrite of a version whose data is encrypted with the legacy scheme: the data is read, encrypted with a new key and
//! written again. The steps are driven one by one on a running server, because only a version on a legacy drive format
//! reaches them through a rotation job.
use super::fixture::TestServer;
use anyhow::anyhow;
use s3lite_batch::batch_rotate::{
    BatchJobKeyRotateEncryption, BatchJobKeyRotateV1, BatchKeyRotationType, ObjectRewrite,
    RewritePlan, SSEKMS, SSES3, keep_tags_and_expiry,
};
use s3lite_iam::AuthPorts;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_service_core::cmd::{ObjectDeleter, SealRequest, new_encrypt_reader, set_encryption_metadata};
use s3lite_service_core::cmd::auth_types::ReqHead;
use s3lite_service_core::cmd::hub_ports::KmsAccess;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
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
use s3lite_services::internal::kms;
use std::collections::HashMap;
use std::sync::Arc;
use anyhow::Result;
use s3lite_services::internal::crypto;
use s3lite_services::admin_types;
use s3lite_services::internal::bucket::replication;
use s3lite_types::reloc::usage::{DeleteMarkerMTime, DeletedObject, ObjectToDelete, ObjectV};
use s3lite_ctx::Ctx;

const KEY_ID: &str = "key-1";
const BUCKET: &str = "bucket";

fn install_kms(server: &TestServer) {
    let builtin = kms::new_builtin(KEY_ID, &[7u8; 32]).expect("builtin kms");
    server.app.cells.cfg.kms.svc_set(Some(Arc::new(*builtin)));
}

fn rotation(type_: BatchKeyRotationType) -> BatchJobKeyRotateV1 {
    let key = if type_ == SSEKMS { KEY_ID } else { "" };
    BatchJobKeyRotateV1 { api_version: "v1".into(), bucket: BUCKET.into(), encryption: BatchJobKeyRotateEncryption { type_, key: key.into(), context: String::new() }, ..Default::default() }
}

/// The metadata of an object that was sealed for the request headers.
async fn sealed_metadata(server: &TestServer, object: &str, extra: &[(&'static str, String)]) -> HashMap<String, String> {
    let mut headers = ::http::HeaderMap::new();
    headers.insert(::http::header::HOST, "127.0.0.1:9000".parse().unwrap());
    for (name, value) in extra {
        headers.insert(::http::HeaderName::from_static(name), value.parse().unwrap());
    }
    let head = ReqHead::new(&::http::Method::PUT, &"/bucket/key".parse::<::http::Uri>().unwrap(), &headers, "10.0.0.1:1234", false);
    let mut metadata = HashMap::new();
    set_encryption_metadata(server.app.host_ports(), &head, BUCKET, object, &mut metadata).await.expect("sealed metadata");
    metadata
}

async fn put_sealed(server: &TestServer, object: &str, data: &[u8], extra: &[(&'static str, String)]) -> ObjectInfo {
    let mut metadata = sealed_metadata(server, object, extra).await;
    metadata.insert(format!("{RESERVED_METADATA_PREFIX}actual-size"), data.len().to_string());
    server.put_object_with(BUCKET, object, data, ObjectOptions { user_defined: metadata, ..Default::default() }).await
}

/// An object whose stored bytes really are the SSE-S3 encryption of `plain`.
async fn put_encrypted(server: &TestServer, object: &str, plain: &[u8]) -> ObjectInfo {
    let mut metadata: HashMap<String, String> = HashMap::new();
    let request = SealRequest { kind: Some(&crypto::S3), key_id: "", key: &[], bucket: BUCKET, object, crypto_ctx: kms::Context::default() };
    let content = Box::new(std::io::Cursor::new(plain.to_vec()));
    let (mut encrypting, _) = new_encrypt_reader(server.app.host_ports(), &Ctx::background().to_token(), content, request, &mut metadata).await.expect("encrypting reader");
    let mut stored = Vec::new();
    std::io::Read::read_to_end(&mut encrypting, &mut stored).expect("encrypted bytes");
    metadata.insert(format!("{RESERVED_METADATA_PREFIX}actual-size"), plain.len().to_string());
    server.put_object_with(BUCKET, object, &stored, ObjectOptions { user_defined: metadata, ..Default::default() }).await
}

fn sse_kms_with_context() -> Vec<(&'static str, String)> {
    use base64::Engine;
    let context = base64::engine::general_purpose::STANDARD.encode(r#"{"project":"x"}"#);
    vec![("x-amz-server-side-encryption", "aws:kms".to_string()), ("x-amz-server-side-encryption-aws-kms-key-id", KEY_ID.to_string()), ("x-amz-server-side-encryption-context", context)]
}

async fn info_of(objects: &Arc<dyn ObjectLayer>, object: &str) -> ObjectInfo {
    objects.get_object_info(&Ctx::background(), BUCKET, object, ObjectOptions::default()).await.expect("object")
}

fn sealed_key(info: &ObjectInfo) -> Option<String> {
    info.user_defined.get(crypto::META_SEALED_KEY_S3).cloned()
}

fn rewrite_of<'a>(rotate: &'a BatchJobKeyRotateV1, ctx: &'a Ctx, server: &TestServer, objects: &'a Arc<dyn ObjectLayer>, (sse_kms, versioned): (bool, bool)) -> ObjectRewrite<'a> {
    ObjectRewrite { rotate, ctx, api: &**objects, app: server.app, sse_kms, versioned, version_suspended: false }
}

/// Reads, encrypts again and writes the version of `info` the way `run` does for a legacy version.
async fn rewrite_legacy(rewrite: &ObjectRewrite<'_>, info: &ObjectInfo, pool: i64) -> Result<()> {
    let mut plan = RewritePlan { destination: rewrite.options_of(&info.version_id), object: info.duplicate(), pool, encryption: rewrite.new_encryption().await? };
    rewrite.reencrypt_data(&mut plan).await?;
    keep_tags_and_expiry(&mut plan.object);
    rewrite.copy_over(plan).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_with_legacy_data_is_read_and_written_again_with_a_new_key() {
    let server = TestServer::start("rot-legacy-single").await;
    install_kms(&server);
    server.make_bucket(BUCKET).await;
    let before = put_encrypted(&server, "old", &[5u8; 300]).await;
    let (objects, ctx, rotate) = (server.objects(), Ctx::background(), rotation(SSES3));
    let rewrite = rewrite_of(&rotate, &ctx, &server, &objects, (false, false));

    rewrite_legacy(&rewrite, &before, -1).await.expect("the rewrite");

    let after = info_of(&objects, "old").await;
    assert_ne!(sealed_key(&before), sealed_key(&after), "the data is encrypted with a new key");
    assert_eq!(after.size, before.size, "the data is encrypted again as it was");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_copy_that_was_read_in_a_pool_is_the_one_that_is_written_again() {
    let server = TestServer::start("rot-legacy-pool").await;
    install_kms(&server);
    server.make_bucket(BUCKET).await;
    let before = put_encrypted(&server, "pooled", &[6u8; 200]).await;
    let (objects, ctx, rotate) = (server.objects(), Ctx::background(), rotation(SSES3));
    let rewrite = rewrite_of(&rotate, &ctx, &server, &objects, (false, false));

    rewrite_legacy(&rewrite, &before, 0).await.expect("the rewrite in the pool");

    assert_ne!(sealed_key(&before), sealed_key(&info_of(&objects, "pooled").await));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_kms_version_keeps_its_context_and_a_versioned_bucket_gets_the_null_version() {
    let server = TestServer::start("rot-legacy-kms").await;
    install_kms(&server);
    server.make_bucket(BUCKET).await;
    let before = put_sealed(&server, "kms", &[7u8; 100], &sse_kms_with_context()).await;
    let (objects, ctx, rotate) = (server.objects(), Ctx::background(), rotation(SSEKMS));
    let rewrite = rewrite_of(&rotate, &ctx, &server, &objects, (true, true));

    let mut plan = RewritePlan { destination: rewrite.options_of(""), object: before.duplicate(), pool: -1, encryption: rewrite.new_encryption().await.expect("encryption") };
    assert!(plan.encryption.context.0.is_empty(), "the job gives no context");
    rewrite.carry_over_kms_context(&mut plan).expect("the context of the version");
    assert_eq!(plan.encryption.context.0.get("project").map(String::as_str), Some("x"), "the version keeps its context");

    rewrite.reencrypt_data(&mut plan).await.expect("the data is encrypted again");
    assert_eq!(plan.destination.version_id, NULL_VERSION_ID, "a versioned bucket gets the null version");
    assert!(plan.object.key_rotation && !plan.object.metadata_only);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_whose_source_is_gone_fails_the_rewrite() {
    let server = TestServer::start("rot-legacy-gone").await;
    install_kms(&server);
    server.make_bucket(BUCKET).await;
    let before = put_encrypted(&server, "gone", &[8u8; 100]).await;
    let (objects, ctx, rotate) = (server.objects(), Ctx::background(), rotation(SSES3));
    let rewrite = rewrite_of(&rotate, &ctx, &server, &objects, (false, false));
    server.delete_object(BUCKET, "gone", ObjectOptions::default()).await.expect("deleted");
    assert!(rewrite_legacy(&rewrite, &before, -1).await.is_err());
}
