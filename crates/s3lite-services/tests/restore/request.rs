//! Request heads for the option builders: a URI, some headers, the trust of replication.
use ::http::{HeaderMap, HeaderName, Method, Uri};
use s3lite_ctx::Ctx;
use s3lite_services::cmd::{ObjRef, ReqHead, apply_replication_trust};

pub const VERSION: &str = "6c1a2f64-8f6e-4bd2-9b1e-0c7a8d9e1f23";
const KEY: &str = "0123456789abcdef0123456789abcdef";

pub fn head(target: &str, pairs: &[(&str, &str)]) -> ReqHead {
    let mut headers = HeaderMap::new();
    for (name, value) in pairs {
        headers.insert(HeaderName::from_bytes(name.as_bytes()).unwrap(), value.parse().unwrap());
    }
    ReqHead::new(&Method::PUT, &target.parse::<Uri>().unwrap(), &headers, "127.0.0.1:1", false)
}

/// The context of a request that an authenticated replication peer made.
pub fn trusted(request: &ReqHead) -> Ctx {
    apply_replication_trust(&Ctx::background(), request, true, true).0
}

pub fn ssec_headers() -> Vec<(&'static str, String)> {
    use base64::Engine;
    let engine = base64::engine::general_purpose::STANDARD;
    vec![
        ("x-amz-server-side-encryption-customer-algorithm", "AES256".to_string()),
        ("x-amz-server-side-encryption-customer-key", engine.encode(KEY)),
        ("x-amz-server-side-encryption-customer-key-md5", "hRasmdxgYDKV3nvbahU1MA==".to_string()),
    ]
}

pub fn head_with(target: &str, extra: Vec<(&str, String)>) -> ReqHead {
    let pairs: Vec<(&str, &str)> = extra.iter().map(|(name, value)| (*name, value.as_str())).collect();
    head(target, &pairs)
}

pub fn object<'name>(bucket: &'name str, name: &'name str) -> ObjRef<'name> {
    ObjRef { bucket, object: name }
}
