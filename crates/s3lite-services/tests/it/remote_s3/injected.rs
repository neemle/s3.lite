use md5::{Digest, Md5};
use parking_lot::Mutex;
use s3lite_testkit::scripted_http::{Fake, Req, Resp};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// A failure the endpoint answers in place of every call of `method` whose path contains the text.
pub(super) struct Injected {
    pub(super) method: &'static str,
    pub(super) path_contains: &'static str,
    /// A query parameter the request must carry, or empty for any request.
    pub(super) query: &'static str,
    pub(super) status: u16,
    pub(super) code: &'static str,
}
