use crate::tests::fake::{Fake, Req, Resp};
use md5::Digest;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// The bucket, key and "bucket/key" of an object level request.
pub(super) struct ObjectTarget {
    pub(super) bucket: String,
    pub(super) key: String,
    pub(super) full: String,
}
