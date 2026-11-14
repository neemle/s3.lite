//! Server API port: the console reaches the server's own admin and S3 APIs the way the Go console does (through
//! signed `madmin` / `S3 client` requests made with the credentials of the logged-in user), so every console
//! operation is authorized and executed by the server itself. `vendor::console_objects::loopback` implements it.
use super::backend::{BackendError, BackendResult, BodyStream};
use super::iam_port::Identity;
use async_trait::async_trait;
use bytes::Bytes;

/// Plane selects the API a request goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plane {
    /// `/minio/admin/v3` + path.
    Admin,
    /// the KMS API: `/minio/kms/v1` + path.
    Kms,
    /// the S3 API: `/{bucket}/{key}` + query.
    S3,
    /// an absolute (presigned) URL, fetched without signing; the adapter only allows the server's own endpoint.
    Url,
}

/// Target redirects a request to another S3/admin endpoint with its own credentials (remote buckets).
#[derive(Debug, Clone, Default)]
pub struct Target {
    pub endpoint: String,
    pub secure: bool,
    pub access_key: String,
    pub secret_key: String,
    pub region: String,
}

/// ServerReq is one request to the server API.
#[derive(Debug, Clone)]
pub struct ServerReq {
    pub plane: Plane,
    pub method: &'static str,
    pub path: String,
    pub query: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
    pub body: Bytes,
    pub target: Option<Target>,
}

impl ServerReq {
    fn new(plane: Plane, method: &'static str, path: impl Into<String>) -> ServerReq {
        ServerReq {
            plane,
            method,
            path: path.into(),
            query: Vec::new(),
            headers: Vec::new(),
            body: Bytes::new(),
            target: None,
        }
    }

    /// admin builds a request to `/minio/admin/v3{path}`.
    pub fn admin(method: &'static str, path: &str) -> ServerReq {
        ServerReq::new(Plane::Admin, method, path)
    }

    /// kms builds a request to `/minio/kms/v1{path}`.
    pub fn kms(method: &'static str, path: &str) -> ServerReq {
        ServerReq::new(Plane::Kms, method, path)
    }

    /// s3 builds a request to the S3 API (`path` starts with the bucket, e.g. `bucket/key`).
    pub fn s3(method: &'static str, path: &str) -> ServerReq {
        ServerReq::new(Plane::S3, method, path)
    }

    /// url builds an unsigned fetch of an absolute URL.
    pub fn url(url: &str) -> ServerReq {
        ServerReq::new(Plane::Url, "GET", url)
    }

    pub fn q(mut self, name: &str, value: &str) -> ServerReq {
        self.query.push((name.to_string(), value.to_string()));
        self
    }

    pub fn h(mut self, name: &str, value: &str) -> ServerReq {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }

    pub fn body(mut self, body: impl Into<Bytes>) -> ServerReq {
        self.body = body.into();
        self
    }

    pub fn to(mut self, target: Target) -> ServerReq {
        self.target = Some(target);
        self
    }
}

/// ServerResp is a fully read response.
#[derive(Debug, Clone, Default)]
pub struct ServerResp {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Bytes,
}

impl ServerResp {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// error_code is the S3/admin error code of a failed response ("" when it carries none).
    pub fn error_code(&self) -> String {
        let t = self.text();
        match serde_json::from_slice::<serde_json::Value>(&self.body) {
            Ok(v) => v.get("Code").and_then(|c| c.as_str()).unwrap_or("").to_string(),
            Err(_) => xml_text(&t, "Code"),
        }
    }

    /// error_message is the human message of a failed response (what Go's `ErrorResponse.Error()` returns).
    pub fn error_message(&self) -> String {
        let t = self.text();
        match serde_json::from_slice::<serde_json::Value>(&self.body) {
            Ok(v) => v.get("Message").and_then(|c| c.as_str()).unwrap_or("").to_string(),
            Err(_) => xml_text(&t, "Message"),
        }
    }
}

/// xml_text returns the text of the first `<tag>` element ("" when absent).
pub fn xml_text(xml: &str, tag: &str) -> String {
    let open = format!("<{}>", tag);
    let Some(start) = xml.find(&open) else { return String::new() };
    let rest = &xml[start + open.len()..];
    let end = rest.find(&format!("</{}>", tag)).unwrap_or(rest.len());
    rest[..end].to_string()
}

/// ServerStream is a response whose body is streamed.
pub struct ServerStream {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: BodyStream,
}

/// PresignReq names the object (version) of a presigned URL and how long it stays valid.
#[derive(Debug, Clone, Copy)]
pub struct PresignReq<'a> {
    pub bucket: &'a str,
    pub key: &'a str,
    pub version: &'a str,
    pub expires_secs: u64,
}

/// ServerApi is the port to the server's admin and S3 APIs.
#[async_trait]
pub trait ServerApi: Send + Sync {
    /// send signs (with the credentials of `who`, or of the request target) and performs the request.
    async fn send(&self, who: &Identity, req: ServerReq) -> BackendResult<ServerResp>;
    /// stream is `send` for large bodies.
    async fn stream(&self, who: &Identity, req: ServerReq) -> BackendResult<ServerStream>;
    /// presign_get is a query-signed GET URL of an object.
    fn presign_get(&self, who: &Identity, req: &PresignReq<'_>) -> BackendResult<String>;
    /// seal encrypts an admin request body with the secret key of `who` (madmin.EncryptData).
    fn seal(&self, who: &Identity, data: &[u8]) -> BackendResult<Vec<u8>>;
    /// open decrypts an admin response body with the secret key of `who` (madmin.DecryptData).
    fn open(&self, who: &Identity, data: &[u8]) -> BackendResult<Vec<u8>>;
}

/// DEFAULT_MESSAGE is the message of unclassified console errors (Go `ErrDefault`).
pub const DEFAULT_MESSAGE: &str = "an error occurred, please try again";

/// failure is the Go console's `ErrorWithContext` for a failed server response: status 500, the generic message
/// and the server's own message as detail.
pub fn failure(resp: &ServerResp) -> BackendError {
    let detail = match resp.error_message() {
        m if m.is_empty() => format!("{}", resp.status),
        m => m,
    };
    if resp.error_code() == "AccessDenied" {
        let message = if resp.body.first() == Some(&b'{') { "access denied" } else { "Access Denied." };
        return BackendError { status: 403, message: message.to_string(), detail };
    }
    if matches!(resp.error_code().as_str(), "SignatureDoesNotMatch" | "InvalidAccessKeyId") {
        return BackendError { status: 403, message: "error please check your current password".to_string(), detail };
    }
    BackendError { status: 500, message: DEFAULT_MESSAGE.to_string(), detail }
}

/// with_context prefixes the error text the way the Go console wraps errors (`error ...: <cause>`); an access
/// denied error shows the whole wrapped text as its message.
pub fn with_context(mut e: BackendError, prefix: &str) -> BackendError {
    e.detail = format!("{}{}", prefix, e.detail);
    if e.status == 403 {
        e.message = e.detail.clone();
    }
    e
}

/// require_ok passes a successful response and turns a failed one into the console error.
pub fn require_ok(resp: ServerResp) -> BackendResult<ServerResp> {
    if resp.ok() {
        Ok(resp)
    } else {
        Err(failure(&resp))
    }
}

/// UnavailableServer is the port before the composition root wires the real one.
pub struct UnavailableServer;

fn unavailable() -> BackendError {
    BackendError::new(503, "Server not initialized, please try again")
}

#[async_trait]
impl ServerApi for UnavailableServer {
    async fn send(&self, _who: &Identity, _req: ServerReq) -> BackendResult<ServerResp> {
        Err(unavailable())
    }

    async fn stream(&self, _who: &Identity, _req: ServerReq) -> BackendResult<ServerStream> {
        Err(unavailable())
    }

    fn presign_get(&self, _who: &Identity, _req: &PresignReq<'_>) -> BackendResult<String> {
        Err(unavailable())
    }

    fn seal(&self, _who: &Identity, _data: &[u8]) -> BackendResult<Vec<u8>> {
        Err(unavailable())
    }

    fn open(&self, _who: &Identity, _data: &[u8]) -> BackendResult<Vec<u8>> {
        Err(unavailable())
    }
}
