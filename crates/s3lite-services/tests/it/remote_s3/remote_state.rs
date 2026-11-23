use md5::{Digest, Md5};
use parking_lot::Mutex;
use s3lite_testkit::scripted_http::{Fake, Req, Resp};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use crate::repl_bed::remote_s3::remote_version::RemoteVersion;
use crate::repl_bed::remote_s3::injected::Injected;
use crate::repl_bed::remote_s3::upload::Upload;

pub struct RemoteState {
    pub bucket: String,
    pub bucket_exists: bool,
    pub versioning_enabled: bool,
    pub health_status: u16,
    pub versions: BTreeMap<String, Vec<RemoteVersion>>,
    pub(super) uploads: HashMap<String, Upload>,
    pub(super) next_id: u64,
    pub(super) injected: Vec<Injected>,
}
