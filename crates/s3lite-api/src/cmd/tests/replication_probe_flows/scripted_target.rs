use s3lite_testkit::http_server::HttpServer;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize};

/// An S3 target that is no s3.lite: it answers the health probe, the bucket, its versioning and the probe objects; the probe call
/// whose number (counted from 1 over the puts and deletes) is `denied` is answered with an access denied.
pub(super) struct ScriptedTarget {
    pub(super) server: HttpServer,
    pub(super) denied: Arc<AtomicUsize>,
    pub(super) calls: Arc<AtomicUsize>,
    /// The versioning of the bucket is not readable any more.
    pub(super) versioning_denied: Arc<AtomicBool>,
}
