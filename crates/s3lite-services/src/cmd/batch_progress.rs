//! PORT OF go-src/cmd/batch-progress.go (190 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::admin_types;
use parking_lot::Mutex as PMutex;

// batchCounts are outcomes of a batch job that a later run of the job would
// see again, and so must be persisted together with the cursor of the walk.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct batchCounts {
    pub objects: i64,
    pub objectsFailed: i64,
    pub deleteMarkersFailed: i64,
    pub versionsSkipped: i64,
    pub keysRefused: i64,
}

impl batchCounts {
    pub fn add(&mut self, o: batchCounts) {
        self.objects += o.objects;
        self.objectsFailed += o.objectsFailed;
        self.deleteMarkersFailed += o.deleteMarkersFailed;
        self.versionsSkipped += o.versionsSkipped;
        self.keysRefused += o.keysRefused;
    }
}

//msgp:ignore batchProgress batchProgressItem batchCounts

// batchProgress is the cursor of a walk whose items are done concurrently.
//
// The items of a walk are numbered in walk order. A key is done when every
// item of it, and every item before it, is done; only then does the cursor
// move past it and its counts become part of the job's counts. The cursor and
// the counts are persisted together, so a job resumed after the cursor
// neither skips an item that was not done nor counts an item twice.
pub(crate) struct batchProgress {
    pub mu: PMutex<batchProgressInner>,
    // TODO(port): Go shares *batchJobInfo between goroutines; raw pointer here
    pub ri: *mut batchJobInfo,
    pub bucket: String,
}

unsafe impl Send for batchProgress {}
unsafe impl Sync for batchProgress {}

pub(crate) struct batchProgressInner {
    pub issued: u64,
    pub next: u64,
    pub pending: HashMap<u64, batchProgressItem>,
    // key is the key of the item last committed, and held are the counts of
    // its items so far.
    pub key: String,
    pub held: batchCounts,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct batchProgressItem {
    pub key: String,
    pub counts: batchCounts,
}

pub(crate) fn newBatchProgress(ri: *mut batchJobInfo, bucket: String) -> batchProgress {
    batchProgress {
        ri,
        bucket,
        mu: PMutex::new(batchProgressInner {
            issued: 0,
            next: 0,
            pending: HashMap::new(),
            key: String::new(),
            held: batchCounts::default(),
        }),
    }
}

impl batchProgress {
    // begin numbers the next item of the walk.
    pub fn begin(&self) -> u64 {
        let mut p = self.mu.lock();
        let seq = p.issued;
        p.issued += 1;
        seq
    }

    // done records item seq, of key, as done with counts.
    pub fn done(&self, seq: u64, key: String, counts: batchCounts) {
        let mut p = self.mu.lock();
        p.pending.insert(seq, batchProgressItem { key: key, counts: counts });
        loop {
            let next = p.next;
            let item = match p.pending.get(&next) {
                Some(item) => item.clone(),
                None => return,
            };
            p.pending.remove(&next);
            p.next += 1;
            if item.key != p.key {
                self.commitLocked(&mut p);
                p.key = item.key.clone();
            }
            p.held.add(item.counts);
        }
    }

    // finish commits the last key if every item of the walk is done. Call it
    // once no item is in progress.
    pub fn finish(&self) {
        let mut p = self.mu.lock();
        if p.next == p.issued {
            self.commitLocked(&mut p);
        }
    }

    pub(crate) fn commitLocked(&self, p: &mut batchProgressInner) {
        if p.key.is_empty() {
            return;
        }
        // SAFETY: Go shares the pointer; guarded by ri.mu below
        let ri = unsafe { &mut *self.ri };
        let mu = ri.mu.write();
        ri.Bucket = self.bucket.clone();
        ri.Object = p.key.clone();
        ri.Objects += p.held.objects;
        ri.ObjectsFailed += p.held.objectsFailed;
        ri.DeleteMarkersFailed += p.held.deleteMarkersFailed;
        ri.VersionsSkippedLocked += p.held.versionsSkipped;
        ri.KeysRefused += p.held.keysRefused;
        drop(mu);
        p.held = batchCounts::default();
    }
}

impl batchJobInfo {
    // countRemoved counts versions a job removed. A removed version is gone for
    // any later run, so it is counted at once, not at the cursor.
    pub(crate) fn countRemoved(&mut self, bucket: &str, objects: i64, markers: i64) {
        let _g = self.mu.write();
        self.Bucket = bucket.to_string();
        self.Objects += objects;
        self.DeleteMarkers += markers;
    }

    // countSkipped counts a version a job left in place because Object Lock
    // protects it, for a job that is counted per run rather than at a cursor.
    pub(crate) fn countSkipped(&mut self) {
        let _g = self.mu.write();
        self.VersionsSkippedLocked += 1;
    }
}

// batchCanonicalPrefixes orders the prefixes of a walk and drops a prefix
// that another one covers. The keys of the walk are then visited once each,
// in one ascending order, which a single cursor can describe.
pub(crate) fn batchCanonicalPrefixes(prefixes: &[String]) -> Vec<String> {
    if prefixes.is_empty() {
        return vec!["".to_string()];
    }
    let mut sorted: Vec<String> = prefixes.to_vec();
    sorted.sort();
    let mut out: Vec<String> = Vec::new();
    for p in sorted {
        if !out.is_empty() && p.starts_with(out[out.len() - 1].as_str()) {
            continue;
        }
        out.push(p);
    }
    out
}

// batchResumeAfter reports whether a resumed walk returned a key after the
// cursor. The cursor key is done; the walk forwards conservatively and
// returns it again. Keys compare as the walk orders them, by name, so a
// directory object comes before the keys under it.
pub(crate) fn batchResumeAfter(cursor: &str, name: &str) -> bool {
    cursor.is_empty() || name > cursor
}

// batchJobStatus is the status response: admin_types.BatchJobStatus with the
// fields this server adds. The added fields are additive; a client that does
// not know them ignores them.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct batchJobStatus {
    pub LastMetric: batchJobStatusMetric,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct batchJobStatusMetric {
    #[serde(flatten)]
    pub JobMetric: admin_types::JobMetric,
    #[serde(rename = "versionsSkippedLocked", skip_serializing_if = "Option::is_none", default)]
    pub VersionsSkippedLocked: Option<i64>,
    #[serde(rename = "keysRefused", skip_serializing_if = "is_zero_i64", default)]
    pub KeysRefused: i64,
    #[serde(rename = "failureReason", skip_serializing_if = "String::is_empty", default)]
    pub FailureReason: String,
    #[serde(rename = "pausedReason", skip_serializing_if = "String::is_empty", default)]
    pub PausedReason: String,
}

fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}

impl batchJobInfo {
    pub fn statusMetric(&self) -> batchJobStatusMetric {
        let _g = self.mu.read();
        let versionsSkipped = self.VersionsSkippedLocked;
        batchJobStatusMetric {
            JobMetric: self.metric(),
            VersionsSkippedLocked: Some(versionsSkipped),
            KeysRefused: self.KeysRefused,
            FailureReason: self.FailureReason.clone(),
            PausedReason: self.PausedReason.clone(),
        }
    }
}
