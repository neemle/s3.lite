//! Helpers of the authorization tests: request heads (signed or not) and a context that carries the request info.
use s3lite_notify::internal::event::target;
use s3lite_request_auth::payload_hash;
use s3lite_s3client::pkg::credentials;
use s3lite_service_core::cmd::service;
use s3lite_service_core::cmd::auth_types::ReqHead;
use s3lite_types::cmd::endpoint::url;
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
use s3lite_s3client::signer::{SignParams, SignRequest, sign_v4_with};
use s3lite_time::Timestamp;

const REGION: &str = "us-east-1";

/// The head of a request signed with SigV4 for `service` as the given credentials (access key, secret key, session token).
pub fn signed_head(method: &str, target: &str, body: &[u8], credentials: (&str, &str, &str), service: &str) -> ReqHead {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let pairs: Vec<(String, String)> = url::form_urlencoded::parse(query.as_bytes()).map(|(key, value)| (key.into_owned(), value.into_owned())).collect();
    let payload_hash = hex::encode(<sha2::Sha256 as sha2::Digest>::digest(body));
    let mut request = SignRequest { method: method.to_string(), host: "127.0.0.1:9000".to_string(), path: path.to_string(), query: pairs, headers: Vec::new() };
    request.set_header("x-amz-content-sha256", &payload_hash);
    let (access_key, secret_key, token) = credentials;
    sign_v4_with(&mut request, &SignParams::new(access_key, secret_key, token, REGION), service, &payload_hash, Timestamp::now());
    let mut builder = ::http::Request::builder().method(method).uri(target).header("host", "127.0.0.1:9000");
    for (name, value) in &request.headers {
        builder = builder.header(name, value);
    }
    let (parts, ()) = builder.body(()).unwrap().into_parts();
    ReqHead::new(&parts.method, &parts.uri, &parts.headers, "127.0.0.1:5555", false)
}

/// The head of a request with no signature: method and target as the request line carries them.
pub fn request_head(method: &str, target: &str) -> ReqHead {
    let mut headers = ::http::HeaderMap::new();
    headers.insert(::http::header::HOST, "127.0.0.1:9000".parse().unwrap());
    ReqHead::new(&::http::Method::from_bytes(method.as_bytes()).unwrap(), &target.parse::<::http::Uri>().unwrap(), &headers, "10.0.0.1:1234", false)
}

/// The bucket and the object a request is about.
pub struct ObjectScope {
    bucket: String,
    object: String,
}

impl ObjectScope {
    pub fn new(bucket: &str, object: &str) -> ObjectScope {
        ObjectScope { bucket: bucket.to_string(), object: object.to_string() }
    }
}

/// A context that carries the request info the authorization reads: who calls (`cred`, `owner`) and what it is about.
pub fn request_ctx(cred: &s3lite_services::internal::auth::Credentials, owner: bool, scope: ObjectScope) -> s3lite_ctx::Ctx {
    let info = s3lite_services::internal::logger::ReqInfo::default();
    info.set_cred(cred.clone());
    info.set_owner(owner);
    info.set_bucket_name(scope.bucket);
    info.set_object_name(scope.object);
    s3lite_services::internal::logger::set_req_info(&s3lite_ctx::Ctx::background(), info)
}
