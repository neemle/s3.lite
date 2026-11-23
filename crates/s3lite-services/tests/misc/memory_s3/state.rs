use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use crate::memory_s3::request::Request;
use crate::memory_s3::fail_rule::FailRule;
use crate::memory_s3::bucket::Bucket;
use crate::memory_s3::upload::Upload;

#[derive(Default)]
pub(super) struct State {
    pub(super) buckets: BTreeMap<String, Bucket>,
    pub(super) uploads: BTreeMap<String, Upload>,
    pub(super) next_id: u64,
    pub(super) page_size: usize,
    pub(super) rules: Vec<FailRule>,
    pub(super) log: Vec<Request>,
    pub(super) aborted_uploads: Vec<String>,
}
