use super::*;

pub(super) const BUCKET: &str = "photos";
pub(super) const OBJECT: &str = "year/report.csv";
pub(super) const VERSION: &str = "00000000-0000-4000-8000-000000000001";
/// The instant a version of these tests was written.
const BEFORE: i64 = 1_700_000_000;

fn stamp() -> Timestamp {
    Timestamp::from_unix(BEFORE, 0).expect("a date inside the range of a timestamp")
}

/// The replication rule of `BUCKET`: one enabled rule for `ARN`, whose delete markers replicate too.
pub(super) fn rule() -> replication::Config {
    replication::Config {
        rules: vec![replication::Rule {
            id: "reports".into(),
            status: replication::ENABLED.into(),
            priority: 1,
            delete_marker_replication: replication::DeleteMarkerReplication { status: replication::ENABLED.into() },
            destination: replication::Destination { bucket: "replica-bucket".into(), arn: ARN.into(), ..Default::default() },
            ..Default::default()
        }],
        ..Default::default()
    }
}

pub(super) fn entry(version: &str, retry_count: i32) -> MRFReplicateEntry {
    MRFReplicateEntry { bucket: BUCKET.to_string(), object: OBJECT.to_string(), version_id: version.to_string(), retry_count, sz: 7, ..Default::default() }
}

/// The backlog of one failed version, keyed as the node keys it.
pub(super) fn backlog(version: &str) -> HashMap<String, MRFReplicateEntry> {
    let mut entries = HashMap::new();
    entries.insert(version.to_string(), entry(version, 1));
    entries
}

/// The bytes of a backlog file: the header of the format and the version, then the entries.
pub(super) fn backlog_file(entries: &HashMap<String, MRFReplicateEntry>) -> Vec<u8> {
    let stored = MRFReplicateEntries { entries: entries.clone(), version: MRF_META_VERSION };
    let mut bytes = vec![0u8; 4];
    bytes[0..2].copy_from_slice(&(MRF_META_FORMAT as u16).to_le_bytes());
    bytes[2..4].copy_from_slice(&(MRF_META_VERSION as u16).to_le_bytes());
    bytes.extend_from_slice(&stored.marshal_msg(Vec::new()).unwrap());
    bytes
}

/// A version of `BUCKET` whose replication is still waiting at the target.
pub(super) fn version(status: &str) -> ObjectInfo {
    ObjectInfo {
        bucket: BUCKET.into(),
        name: OBJECT.into(),
        version_id: VERSION.into(),
        size: 7,
        mod_time: stamp(),
        replication_status: replication::StatusType(status.into()),
        ..Default::default()
    }
}

/// One drive of this node, kept in memory: it holds the bytes written to it under their volume and
/// path, which is all the backlog of failed replications asks of a drive.
#[derive(Default)]
pub(super) struct BacklogDrive {
    /// The bytes this drive holds, by volume and path.
    pub(super) files: Mutex<HashMap<(String, String), Vec<u8>>>,
    /// Every file this drive took, as `volume|path`.
    pub(super) writes: Mutex<Vec<String>>,
    /// Every file this drive was asked to remove, as `volume|path`.
    pub(super) removes: Mutex<Vec<String>>,
    /// Set when the next read of this drive must fail instead of answering.
    pub(super) unreadable: AtomicBool,
    /// How many writes this drive must refuse before it takes one again.
    pub(super) refusing: AtomicUsize,
}

impl BacklogDrive {
    pub(super) fn holds(&self, volume: &str, path: &str) -> Option<Vec<u8>> {
        self.files.lock().unwrap().get(&(volume.to_string(), path.to_string())).cloned()
    }

    pub(super) fn put(&self, volume: &str, path: &str, bytes: Vec<u8>) {
        self.files.lock().unwrap().insert((volume.to_string(), path.to_string()), bytes);
    }
}
