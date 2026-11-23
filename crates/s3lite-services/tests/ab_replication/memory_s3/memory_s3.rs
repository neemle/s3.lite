use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use crate::memory_s3::request::Request;
use crate::memory_s3::stored_version::StoredVersion;
use crate::memory_s3::object_spec::ObjectSpec;
use crate::memory_s3::fail_rule::FailRule;
use crate::memory_s3::bucket::Bucket;
use crate::memory_s3::state::State;
use crate::memory_s3::read_upload::{accept_loop, store_version};

/// The running endpoint; dropping it stops the accept loop.
pub struct MemoryS3 {
    address: std::net::SocketAddr,
    state: Arc<Mutex<State>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for MemoryS3 {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl MemoryS3 {
pub async fn start() -> MemoryS3 {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let address = listener.local_addr().expect("address");
        let state = Arc::new(Mutex::new(State { page_size: 1000, ..Default::default() }));
        let shared = state.clone();
        let task = tokio::spawn(accept_loop(listener, shared));
        MemoryS3 { address, state, task }
    }

/// `http://host:port`.
    pub fn endpoint(&self) -> String {
        format!("http://{}", self.address)
    }

pub fn make_bucket(&self, bucket: &str, versioned: bool) {
        self.state.lock().unwrap().buckets.insert(bucket.to_string(), Bucket { versioned, objects: BTreeMap::new() });
    }

/// Stores a version; the version id is the one of the spec, else a new one in a versioned bucket. Returns the id.
    pub fn put(&self, bucket: &str, key: &str, spec: ObjectSpec) -> String {
        let mut state = self.state.lock().unwrap();
        let mut version = spec.0;
        let versioned = state.buckets.get(bucket).expect("bucket").versioned;
        if version.version_id.is_empty() && versioned {
            state.next_id += 1;
            version.version_id = format!("version-{}", state.next_id);
        }
        let id = version.version_id.clone();
        store_version(state.buckets.get_mut(bucket).expect("bucket"), key, version);
        id
    }

/// The newest version of a key, delete markers included.
    pub fn latest(&self, bucket: &str, key: &str) -> Option<StoredVersion> {
        self.state.lock().unwrap().buckets.get(bucket)?.objects.get(key)?.first().cloned()
    }

/// All versions of a key, newest first.
    pub fn versions(&self, bucket: &str, key: &str) -> Vec<StoredVersion> {
        self.state.lock().unwrap().buckets.get(bucket).and_then(|found| found.objects.get(key)).cloned().unwrap_or_default()
    }

/// The keys of a bucket.
    pub fn keys(&self, bucket: &str) -> Vec<String> {
        self.state.lock().unwrap().buckets.get(bucket).map(|found| found.objects.keys().cloned().collect()).unwrap_or_default()
    }

pub fn requests(&self) -> Vec<Request> {
        self.state.lock().unwrap().log.clone()
    }

/// The recorded requests with this method whose path contains `path_part`.
    pub fn requests_of(&self, method: &str, path_part: &str) -> Vec<Request> {
        self.requests().into_iter().filter(|request| request.method == method && request.path.contains(path_part)).collect()
    }

pub fn aborted_uploads(&self) -> Vec<String> {
        self.state.lock().unwrap().aborted_uploads.clone()
    }

pub fn fail(&self, rule: FailRule) {
        self.state.lock().unwrap().rules.push(rule);
    }
}
