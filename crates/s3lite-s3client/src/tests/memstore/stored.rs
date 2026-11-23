use crate::tests::fake::{Fake, Req, Resp};
use md5::Digest;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub(crate) struct Stored {
    pub data: Vec<u8>,
    pub content_type: String,
    pub meta: Vec<(String, String)>,
}
