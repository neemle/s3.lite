//! Helpers of the authorization tests: request heads and the request context they run under.
use s3lite_notify::internal::event::target;
use s3lite_service_core::cmd::auth_types::ReqHead;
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

/// The head of a request with no signature: method and target as the request line carries them.
pub fn request_head(method: &str, target: &str) -> ReqHead {
    let mut headers = ::http::HeaderMap::new();
    headers.insert(::http::header::HOST, "127.0.0.1:9000".parse().unwrap());
    ReqHead::new(&::http::Method::from_bytes(method.as_bytes()).unwrap(), &target.parse::<::http::Uri>().unwrap(), &headers, "10.0.0.1:1234", false)
}

/// The bucket, the object and the version a request is about.
pub struct ObjectScope {
    bucket: String,
    object: String,
    version_id: String,
}

impl ObjectScope {
    pub fn new(bucket: &str, object: &str) -> ObjectScope {
        ObjectScope { bucket: bucket.to_string(), object: object.to_string(), version_id: String::new() }
    }

    pub fn version(mut self, version_id: &str) -> ObjectScope {
        self.version_id = version_id.to_string();
        self
    }
}

/// A context that carries the request info the authorization reads: who calls (`cred`, `owner`) and what it is about.
pub fn request_ctx(cred: &s3lite_services::internal::auth::Credentials, owner: bool, scope: ObjectScope) -> s3lite_ctx::Ctx {
    let info = s3lite_services::internal::logger::ReqInfo::default();
    info.set_cred(cred.clone());
    info.set_owner(owner);
    info.set_bucket_name(scope.bucket);
    info.set_object_name(scope.object);
    info.set_version_id(scope.version_id);
    s3lite_services::internal::logger::set_req_info(&s3lite_ctx::Ctx::background(), info)
}
