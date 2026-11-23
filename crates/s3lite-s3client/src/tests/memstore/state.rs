use crate::tests::fake::{Fake, Req, Resp};
use md5::Digest;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use crate::tests::memstore::stored::Stored;
use crate::tests::memstore::upload::Upload;

#[derive(Default)]
pub(crate) struct State {
    /// "bucket/key" -> (data, content type, extra response headers)
    pub objects: BTreeMap<String, Stored>,
    pub uploads: BTreeMap<String, Upload>,
    pub next_upload: u32,
    /// Fail the n-th part upload (1-based) with a 500 that is not retried by the client.
    pub fail_part: Option<u32>,
    pub aborted: Vec<String>,
    pub page_size: usize,
    /// Refuse the completion of every upload.
    pub fail_complete: bool,
}
