use md5::{Digest, Md5};
use parking_lot::Mutex;
use s3lite_testkit::scripted_http::{Fake, Req, Resp};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

pub(super) struct Upload {
    pub(super) key: String,
    pub(super) parts: BTreeMap<u32, Vec<u8>>,
    pub(super) headers: Vec<(String, String)>,
}
