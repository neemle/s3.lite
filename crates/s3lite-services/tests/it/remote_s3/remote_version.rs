use md5::{Digest, Md5};
use parking_lot::Mutex;
use s3lite_testkit::scripted_http::{Fake, Req, Resp};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// One version of a key of the remote bucket.
#[derive(Clone, Default)]
pub struct RemoteVersion {
    pub version_id: String,
    pub data: Vec<u8>,
    /// The `x-amz-meta-*` and other stored headers, lower-cased.
    pub headers: Vec<(String, String)>,
    pub tags: Vec<(String, String)>,
    pub delete_marker: bool,
}

impl RemoteVersion {
pub fn etag(&self) -> String {
        hex::encode(Md5::digest(&self.data))
    }

pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }
}
