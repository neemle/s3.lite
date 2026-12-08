use parking_lot::Mutex;
use s3lite_testkit::scripted_http::Fake;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use super::remote_version::RemoteVersion;
use super::injected::Injected;
use super::remote_state::RemoteState;
use super::call_object::{handle, next_version_id};

pub struct RemoteS3 {
    pub fake: Fake,
    pub state: Arc<Mutex<RemoteState>>,
}

impl RemoteS3 {
/// A versioned bucket with the given name.
    pub async fn start(bucket: &str) -> RemoteS3 {
        let state = Arc::new(Mutex::new(RemoteState { bucket: bucket.to_string(), bucket_exists: true, versioning_enabled: true, health_status: 200, drop_content_range: false, versions: BTreeMap::new(), uploads: HashMap::new(), next_id: 0, injected: Vec::new() }));
        let handler_state = state.clone();
        let fake = Fake::start(move |request| handle(&handler_state, request)).await;
        RemoteS3 { fake, state }
    }

/// `host:port` as the endpoint of a bucket target.
    pub fn endpoint(&self) -> String {
        self.fake.host()
    }

/// The versions of a key, oldest first.
    pub fn versions(&self, key: &str) -> Vec<RemoteVersion> {
        self.state.lock().versions.get(key).cloned().unwrap_or_default()
    }

/// The newest version of a key that is not a delete marker.
    pub fn latest(&self, key: &str) -> Option<RemoteVersion> {
        self.versions(key).into_iter().rev().find(|version| !version.delete_marker)
    }

/// Stores a version as if a replication of another site had written it.
    pub fn store(&self, key: &str, data: &[u8], headers: &[(&str, &str)]) -> String {
        let mut state = self.state.lock();
        let version_id = next_version_id(&mut state);
        let headers = headers.iter().map(|(name, value)| (name.to_ascii_lowercase(), (*value).to_string())).collect();
        state.versions.entry(key.to_string()).or_default().push(RemoteVersion { version_id: version_id.clone(), data: data.to_vec(), headers, ..Default::default() });
        version_id
    }

/// Every later call of the method whose path contains the text is answered with the error.
    pub fn fail_always(&self, method: &'static str, path_contains: &'static str, status: u16, code: &'static str) {
        self.state.lock().injected.push(Injected { method, path_contains, query: "", status, code, ready: false, message: "injected failure" });
    }

/// The same for the calls that carry the query parameter (the part uploads and the completion of an upload have `uploadId`);
    /// the failure is the status and the code of the answer.
    #[allow(dead_code)]
    pub fn fail_always_with_query(&self, method: &'static str, path_contains: &'static str, query: &'static str, (status, code): (u16, &'static str)) {
        self.state.lock().injected.push(Injected { method, path_contains, query, status, code, ready: false, message: "injected failure" });
    }

/// The same failure of a call of the method, with the header that tells that the target is ready for a delete marker.
    #[allow(dead_code)] // other binaries that include this server use it
    pub fn fail_always_ready(&self, method: &'static str, path_contains: &'static str, status: u16, code: &'static str) {
        self.state.lock().injected.push(Injected { method, path_contains, query: "", status, code, ready: true, message: "injected failure" });
    }

/// The same failure of a call of the method, with a message of its own.
    #[allow(dead_code)] // other binaries that include this server use it
    pub fn fail_always_saying(&self, method: &'static str, path_contains: &'static str, status: u16, code: &'static str, message: &'static str) {
        self.state.lock().injected.push(Injected { method, path_contains, query: "", status, code, ready: false, message });
    }

pub fn clear_failures(&self) {
        self.state.lock().injected.clear();
    }
}
