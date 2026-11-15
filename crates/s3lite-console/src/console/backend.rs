//! Console backend port: the only thing the console HTTP adapter knows about the storage core.
//! The adapter (`console::router`, `console::*_api`) depends on this trait; the implementation
//! over the object layer lives in `console::object_backend` and is wired by the composition root.
use async_trait::async_trait;
use bytes::Bytes;

/// BackendError is an error the console can show: HTTP status plus message/detail (swagger `ApiError`).
#[derive(Debug, Clone)]
pub struct BackendError {
    pub status: u16,
    pub message: String,
    pub detail: String,
}

pub type BackendResult<T> = std::result::Result<T, BackendError>;

impl BackendError {
    pub fn new(status: u16, message: impl Into<String>) -> BackendError {
        let message = message.into();
        BackendError { status, detail: message.clone(), message }
    }

    pub fn bad_request(message: impl Into<String>) -> BackendError {
        BackendError::new(400, message)
    }

    pub fn unauthorized(message: impl Into<String>) -> BackendError {
        BackendError::new(401, message)
    }

    pub fn not_found(message: impl Into<String>) -> BackendError {
        BackendError::new(404, message)
    }

    pub fn internal(message: impl Into<String>) -> BackendError {
        BackendError::new(500, message)
    }
}

/// BucketEntry describes one bucket.
#[derive(Debug, Clone, Default)]
pub struct BucketEntry {
    pub name: String,
    /// RFC 3339 creation time ("" when unknown).
    pub created: String,
    pub versioning: bool,
    pub locking: bool,
}

/// MakeBucketReq is the create-bucket request.
#[derive(Debug, Clone, Default)]
pub struct MakeBucketReq {
    pub name: String,
    pub locking: bool,
    pub versioning: bool,
}

/// ListReq selects the objects to list.
#[derive(Debug, Clone, Default)]
pub struct ListReq {
    pub bucket: String,
    pub prefix: String,
    pub recursive: bool,
    pub versions: bool,
    pub limit: usize,
}

/// ObjectEntry is one listed object, version, delete marker or common prefix ("folder": key ends with '/').
#[derive(Debug, Clone, Default)]
pub struct ObjectEntry {
    pub name: String,
    pub size: i64,
    pub last_modified: String,
    pub etag: String,
    pub content_type: String,
    pub version_id: String,
    pub is_latest: bool,
    pub is_delete_marker: bool,
}

/// ObjectMeta is the entry plus the user metadata of the object.
#[derive(Debug, Clone, Default)]
pub struct ObjectMeta {
    pub entry: ObjectEntry,
    pub user_defined: Vec<(String, String)>,
}

/// BodyStream carries the object bytes chunk by chunk (back pressure through the bounded channel).
pub type BodyStream = tokio::sync::mpsc::Receiver<std::io::Result<Bytes>>;

/// ObjectData is an object download: its metadata and the streamed body.
pub struct ObjectData {
    pub entry: ObjectEntry,
    pub body: BodyStream,
}

/// PutReq is an upload (the body is buffered by the adapter, bounded by `MAX_UPLOAD_BYTES`).
pub struct PutReq {
    pub bucket: String,
    pub key: String,
    pub content_type: String,
    pub data: Vec<u8>,
}

/// DeleteReq deletes one key, one version or (recursive) everything below a prefix.
#[derive(Debug, Clone, Default)]
pub struct DeleteReq {
    pub bucket: String,
    pub key: String,
    pub version_id: String,
    pub recursive: bool,
}

/// DriveInfo is one drive of a server in the admin info.
#[derive(Debug, Clone, Default)]
pub struct DriveInfo {
    pub endpoint: String,
    pub path: String,
    pub state: String,
    pub uuid: String,
    pub total: u64,
    pub used: u64,
    pub available: u64,
    pub healing: bool,
}

/// ServerInfo is one server of the deployment.
#[derive(Debug, Clone, Default)]
pub struct ServerInfo {
    pub endpoint: String,
    pub version: String,
    pub commit: String,
    pub state: String,
    pub uptime_secs: u64,
    pub drives: Vec<DriveInfo>,
}

/// AdminInfo summarises the deployment for the dashboard (zeros where unknown).
#[derive(Debug, Clone, Default)]
pub struct AdminInfo {
    pub buckets: u64,
    pub objects: u64,
    pub usage: u64,
    pub backend_type: String,
    pub online_drives: i64,
    pub offline_drives: i64,
    pub standard_parity: i64,
    pub rr_parity: i64,
    pub servers: Vec<ServerInfo>,
}

/// ConsoleBackend is the port the console adapter drives.
#[async_trait]
pub trait ConsoleBackend: Send + Sync {
    /// authenticate validates login credentials against the server credentials.
    fn authenticate(&self, access_key: &str, secret_key: &str) -> BackendResult<()>;
    /// endpoint is the S3 endpoint announced in the session (may be empty).
    fn endpoint(&self) -> String;
    async fn list_buckets(&self) -> BackendResult<Vec<BucketEntry>>;
    async fn bucket_info(&self, name: &str) -> BackendResult<BucketEntry>;
    async fn make_bucket(&self, req: &MakeBucketReq) -> BackendResult<()>;
    async fn delete_bucket(&self, name: &str) -> BackendResult<()>;
    async fn list_objects(&self, req: &ListReq) -> BackendResult<Vec<ObjectEntry>>;
    async fn object_info(&self, bucket: &str, key: &str, version_id: &str) -> BackendResult<ObjectMeta>;
    async fn get_object(&self, bucket: &str, key: &str, version_id: &str) -> BackendResult<ObjectData>;
    async fn put_object(&self, req: PutReq) -> BackendResult<()>;
    async fn delete_object(&self, req: &DeleteReq) -> BackendResult<()>;
    /// admin_info summarises servers, drives and usage for the dashboard.
    async fn admin_info(&self) -> BackendResult<AdminInfo>;
}

/// MAX_UPLOAD_BYTES bounds a buffered console upload (milestone 1: no streaming multipart yet).
pub const MAX_UPLOAD_BYTES: usize = 1 << 30;
