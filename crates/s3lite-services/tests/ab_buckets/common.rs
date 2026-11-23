//! What the tests of the bucket configuration share: a server with a bucket, the documents of every configuration kind and
//! the raw files of the bucket metadata under the system volume.
use anyhow::Error;
use s3lite_bucket_meta::BucketMetadataSys;
use s3lite_bucket_meta::ports_impl::concrete_bucket_metadata_sys;
use s3lite_erasure::env::EngineHost;
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_service_core::cmd::{
    BUCKET_METADATA_FORMAT, BUCKET_METADATA_VERSION, BucketMetadata, ObjectDeleter, ObjectIO,
};
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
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
use s3lite_ctx::Ctx;
use s3lite_testkit::services_server::TestServer;
use std::sync::Arc;

pub const BUCKET: &str = "docs";
pub const S3_NAMESPACE: &str = "http://s3.amazonaws.com/doc/2006-03-01/";

pub const POLICY_DOCUMENT: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"AWS":["*"]},"Action":["s3:GetObject"],"Resource":["arn:aws:s3:::docs/*"]}]}"#;
pub const QUOTA_DOCUMENT: &str = r#"{"quota":1048576,"quotatype":"hard"}"#;

pub fn lifecycle_document() -> String {
    format!(r#"<LifecycleConfiguration xmlns="{S3_NAMESPACE}"><Rule><ID>expire</ID><Status>Enabled</Status><Filter><Prefix>tmp/</Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>"#)
}

pub fn transition_only_document() -> String {
    format!(r#"<LifecycleConfiguration xmlns="{S3_NAMESPACE}"><Rule><ID>keep</ID><Status>Enabled</Status><Filter><Prefix>cold/</Prefix></Filter><Transition><Days>1</Days><StorageClass>WARM</StorageClass></Transition></Rule></LifecycleConfiguration>"#)
}

pub fn sse_document() -> String {
    format!(r#"<ServerSideEncryptionConfiguration xmlns="{S3_NAMESPACE}"><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>"#)
}

pub fn tagging_document() -> String {
    format!(r#"<Tagging xmlns="{S3_NAMESPACE}"><TagSet><Tag><Key>team</Key><Value>storage</Value></Tag></TagSet></Tagging>"#)
}

pub fn lock_document() -> String {
    format!(r#"<ObjectLockConfiguration xmlns="{S3_NAMESPACE}"><ObjectLockEnabled>Enabled</ObjectLockEnabled></ObjectLockConfiguration>"#)
}

pub fn lock_with_default_retention(mode: &str, days: u32) -> String {
    format!(r#"<ObjectLockConfiguration xmlns="{S3_NAMESPACE}"><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>{mode}</Mode><Days>{days}</Days></DefaultRetention></Rule></ObjectLockConfiguration>"#)
}

pub fn versioning_document(status: &str) -> String {
    format!(r#"<VersioningConfiguration xmlns="{S3_NAMESPACE}"><Status>{status}</Status></VersioningConfiguration>"#)
}

pub fn cors_document() -> String {
    format!(r#"<CORSConfiguration xmlns="{S3_NAMESPACE}"><CORSRule><AllowedOrigin>*</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>"#)
}

/// A server with the bucket [`BUCKET`].
pub async fn server_with_bucket(tag: &str) -> TestServer {
    let server = TestServer::start(tag).await;
    server.make_bucket(BUCKET).await;
    server
}

pub fn metadata_sys(server: &TestServer) -> Arc<BucketMetadataSys> {
    concrete_bucket_metadata_sys(&server.app.buckets.bucket_metadata_sys)
}

/// Stores a file under the system volume of the deployment, as the legacy and the current writers did.
pub async fn put_system_file(server: &TestServer, path: &str, data: &[u8]) {
    let meta = server.objects().sys_dirs().meta().to_string();
    server.put_object(&meta, path, data).await;
}

/// Removes the metadata file the making of the bucket wrote: a bucket with a metadata file is not a legacy bucket.
pub async fn remove_metadata_file(server: &TestServer, bucket: &str) {
    let objects = server.objects();
    let meta = objects.sys_dirs().meta().to_string();
    ObjectLayer::delete_object(&*objects, &Ctx::background(), &meta, &metadata_file(bucket), ObjectOptions::default()).await.expect("the metadata file is removed");
}

pub fn metadata_file(bucket: &str) -> String {
    format!("{BUCKET_META_PREFIX}/{bucket}/{BUCKET_METADATA_FILE}")
}

/// The bytes of a bucket metadata file with the header the loader checks.
pub fn encoded_metadata(metadata: &BucketMetadata) -> Vec<u8> {
    let mut header = Vec::new();
    header.extend_from_slice(&BUCKET_METADATA_FORMAT.to_le_bytes());
    header.extend_from_slice(&BUCKET_METADATA_VERSION.to_le_bytes());
    metadata.marshal_msg(header).expect("encoded metadata")
}

/// The error of a result that must be one, whatever the Debug of what it would have carried.
pub trait Failure {
    fn failure(self) -> Error;
}

impl<Value> Failure for std::result::Result<Value, Error> {
    fn failure(self) -> Error {
        match self {
            Ok(_) => panic!("an error was expected"),
            Err(error) => error,
        }
    }
}

pub fn ctx() -> Ctx {
    Ctx::background()
}

/// A context that carries the request info the authorization reads: who calls (`cred`, `owner`) and the object it is about.
pub fn request_ctx(cred: &s3lite_services::internal::auth::Credentials, owner: bool, bucket: &str, object: &str) -> Ctx {
    let info = s3lite_services::internal::logger::ReqInfo::default();
    info.set_cred(cred.clone());
    info.set_owner(owner);
    info.set_bucket_name(bucket.to_string());
    info.set_object_name(object.to_string());
    s3lite_services::internal::logger::set_req_info(&Ctx::background(), info)
}
