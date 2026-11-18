//! PORT OF go-src/cmd/batch-progress.go (190 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::admin_types;
use parking_lot::Mutex as PMutex;

// batchCounts are outcomes of a batch job that a later run of the job would
// see again, and so must be persisted together with the cursor of the walk.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct BatchCounts {
    pub objects: i64,
    pub objects_failed: i64,
    pub delete_markers_failed: i64,
    pub versions_skipped: i64,
    pub keys_refused: i64,
}

impl BatchCounts {
    pub fn add(&mut self, counts: BatchCounts) {
        self.objects += counts.objects;
        self.objects_failed += counts.objects_failed;
        self.delete_markers_failed += counts.delete_markers_failed;
        self.versions_skipped += counts.versions_skipped;
        self.keys_refused += counts.keys_refused;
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
pub(crate) struct BatchProgress {
    pub mu: PMutex<BatchProgressInner>,
    // TODO(port): Go shares *batchJobInfo between goroutines; raw pointer here
    pub ri: *mut BatchJobInfo,
    pub bucket: String,
}

unsafe impl Send for BatchProgress {}
unsafe impl Sync for BatchProgress {}

pub(crate) struct BatchProgressInner {
    pub issued: u64,
    pub next: u64,
    pub pending: HashMap<u64, BatchProgressItem>,
    // key is the key of the item last committed, and held are the counts of
    // its items so far.
    pub key: String,
    pub held: BatchCounts,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct BatchProgressItem {
    pub key: String,
    pub counts: BatchCounts,
}

pub(crate) fn new_batch_progress(ri: *mut BatchJobInfo, bucket: String) -> BatchProgress {
    BatchProgress {
        ri,
        bucket,
        mu: PMutex::new(BatchProgressInner {
            issued: 0,
            next: 0,
            pending: HashMap::new(),
            key: String::new(),
            held: BatchCounts::default(),
        }),
    }
}

impl BatchProgress {
    // begin numbers the next item of the walk.
    pub fn begin(&self) -> u64 {
        let mut progress = self.mu.lock();
        let seq = progress.issued;
        progress.issued += 1;
        seq
    }

    // done records item seq, of key, as done with counts.
    pub fn done(&self, seq: u64, key: String, counts: BatchCounts) {
        let mut progress = self.mu.lock();
        progress.pending.insert(seq, BatchProgressItem { key: key, counts: counts });
        loop {
            let next = progress.next;
            let item = match progress.pending.get(&next) {
                Some(item) => item.clone(),
                None => return,
            };
            progress.pending.remove(&next);
            progress.next += 1;
            if item.key != progress.key {
                self.commit_locked(&mut progress);
                progress.key = item.key.clone();
            }
            progress.held.add(item.counts);
        }
    }

    // finish commits the last key if every item of the walk is done. Call it
    // once no item is in progress.
    pub fn finish(&self) {
        let mut progress = self.mu.lock();
        if progress.next == progress.issued {
            self.commit_locked(&mut progress);
        }
    }

    pub(crate) fn commit_locked(&self, progress: &mut BatchProgressInner) {
        if progress.key.is_empty() {
            return;
        }
        // SAFETY: Go shares the pointer; guarded by ri.mu below
        let ri = unsafe { &mut *self.ri };
        let mu = ri.mu.write();
        ri.bucket = self.bucket.clone();
        ri.object = progress.key.clone();
        ri.objects += progress.held.objects;
        ri.objects_failed += progress.held.objects_failed;
        ri.delete_markers_failed += progress.held.delete_markers_failed;
        ri.versions_skipped_locked += progress.held.versions_skipped;
        ri.keys_refused += progress.held.keys_refused;
        drop(mu);
        progress.held = BatchCounts::default();
    }
}

impl BatchJobInfo {
    // countRemoved counts versions a job removed. A removed version is gone for
    // any later run, so it is counted at once, not at the cursor.
    pub(crate) fn count_removed(&mut self, bucket: &str, objects: i64, markers: i64) {
        let _g = self.mu.write();
        self.bucket = bucket.to_string();
        self.objects += objects;
        self.delete_markers += markers;
    }

    // countSkipped counts a version a job left in place because Object Lock
    // protects it, for a job that is counted per run rather than at a cursor.
    pub(crate) fn count_skipped(&mut self) {
        let _g = self.mu.write();
        self.versions_skipped_locked += 1;
    }
}

// batchCanonicalPrefixes orders the prefixes of a walk and drops a prefix
// that another one covers. The keys of the walk are then visited once each,
// in one ascending order, which a single cursor can describe.
pub(crate) fn batch_canonical_prefixes(prefixes: &[String]) -> Vec<String> {
    if prefixes.is_empty() {
        return vec!["".to_string()];
    }
    let mut sorted: Vec<String> = prefixes.to_vec();
    sorted.sort();
    let mut out: Vec<String> = Vec::new();
    for prefix in sorted {
        if !out.is_empty() && prefix.starts_with(out[out.len() - 1].as_str()) {
            continue;
        }
        out.push(prefix);
    }
    out
}

// batchResumeAfter reports whether a resumed walk returned a key after the
// cursor. The cursor key is done; the walk forwards conservatively and
// returns it again. Keys compare as the walk orders them, by name, so a
// directory object comes before the keys under it.
pub(crate) fn batch_resume_after(cursor: &str, name: &str) -> bool {
    cursor.is_empty() || name > cursor
}

// batchJobStatus is the status response: admin_types.BatchJobStatus with the
// fields this server adds. The added fields are additive; a client that does
// not know them ignores them.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "batchJobStatus")]
pub struct BatchJobStatus {
    #[serde(rename = "LastMetric")]
    pub last_metric: BatchJobStatusMetric,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "batchJobStatusMetric")]
pub struct BatchJobStatusMetric {
    #[serde(flatten)]
    pub job_metric: admin_types::JobMetric,
    #[serde(rename = "versionsSkippedLocked", skip_serializing_if = "Option::is_none", default)]
    pub versions_skipped_locked: Option<i64>,
    #[serde(rename = "keysRefused", skip_serializing_if = "is_zero_i64", default)]
    pub keys_refused: i64,
    #[serde(rename = "failureReason", skip_serializing_if = "String::is_empty", default)]
    pub failure_reason: String,
    #[serde(rename = "pausedReason", skip_serializing_if = "String::is_empty", default)]
    pub paused_reason: String,
}

fn is_zero_i64(value: &i64) -> bool {
    *value == 0
}

impl BatchJobInfo {
    pub fn status_metric(&self) -> BatchJobStatusMetric {
        let _g = self.mu.read();
        let versions_skipped = self.versions_skipped_locked;
        BatchJobStatusMetric {
            job_metric: self.metric(),
            versions_skipped_locked: Some(versions_skipped),
            keys_refused: self.keys_refused,
            failure_reason: self.failure_reason.clone(),
            paused_reason: self.paused_reason.clone(),
        }
    }
}
