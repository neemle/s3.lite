use crate::tests::fake::{Fake, Req, Resp};
use md5::Digest;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub(crate) struct Upload {
    pub key: String,
    pub parts: BTreeMap<u32, Vec<u8>>,
    pub content_type: String,
}
