use std::collections::{BTreeMap, HashMap};
use super::remote_version::RemoteVersion;
use super::injected::Injected;
use super::upload::Upload;

pub struct RemoteState {
    pub bucket: String,
    pub bucket_exists: bool,
    pub versioning_enabled: bool,
    pub health_status: u16,
    /// A ranged read is answered without the header that tells the whole size.
    pub drop_content_range: bool,
    pub versions: BTreeMap<String, Vec<RemoteVersion>>,
    pub(super) uploads: HashMap<String, Upload>,
    pub(super) next_id: u64,
    pub(super) injected: Vec<Injected>,
}
