//! Receiver-side purge barrier for delete markers (upstream #217; design spec node 9fc740f2, DOS-87).
//!
//! A purged delete marker must not come back through a creation that was already on its way (queued, in MRF, or sent
//! by another site). Every site that physically removes a marker of a replicated bucket therefore writes a small
//! durable record under the bucket's system prefix, while it still holds the object lock; a replicated marker
//! creation of the same VersionID checks the record under the same lock and is answered as done without writing.
//! The record doubles as the durable queue of the residue heal: a purge that a write quorum acknowledged while a
//! minority of drives was down leaves marker copies there, and the scanner sweeper re-queues their heal until every
//! drive of every pool lacks the version (the in-memory MRF entry does not survive a crash).
//!
//! Additive on-disk state only: a new object under `buckets/<bucket>/.purged-markers/` of the system bucket, which
//! older nodes never read.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::internal::bucket::replication;
use sha2::{Digest, Sha256};

/// purgeRecordRetention is how long a confirmed record keeps rejecting a late creation (covers the replication
/// retry horizon). An unconfirmed record is never reclaimed: its heal has not converged.
pub const purgeRecordRetention: Duration = Duration::from_secs(30 * 24 * 3600);

/// purgedMarkersDir is the name of the record directory under the bucket's system prefix.
pub const purgedMarkersDir: &str = ".purged-markers";

/// purgeRecord is the body of one record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct purgeRecord {
    pub object: String,
    #[serde(rename = "versionId")]
    pub versionID: String,
    /// purgedAt is the unix time (nanoseconds) at which the marker was physically removed.
    pub purgedAt: i64,
    /// confirmed is set once every drive of every pool was seen without the version.
    pub confirmed: bool,
}

/// sweepAction is what the sweeper does with one record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum sweepAction {
    Keep,
    Verify,
    Reclaim,
}

impl purgeRecord {
    pub fn new(object: &str, versionID: &str, now: i64) -> purgeRecord {
        purgeRecord { object: object.to_string(), versionID: versionID.to_string(), purgedAt: now, confirmed: false }
    }

    pub fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    pub fn decode(buf: &[u8]) -> Result<purgeRecord> {
        Ok(serde_json::from_slice(buf)?)
    }

    /// action decides, from the record and the clock alone, what the sweeper does: an unconfirmed record is verified
    /// again, a confirmed one is reclaimed only after the retention, never earlier.
    pub fn action(&self, now: i64) -> sweepAction {
        if !self.confirmed {
            return sweepAction::Verify;
        }
        if now.saturating_sub(self.purgedAt) > purgeRecordRetention.as_nanos() as i64 {
            return sweepAction::Reclaim;
        }
        sweepAction::Keep
    }
}

/// purgeRecordPrefix is the system-bucket prefix of the records of one bucket.
pub fn purgeRecordPrefix(bucket: &str) -> String {
    format!("{bucketMetaPrefix}/{bucket}/{purgedMarkersDir}/")
}

/// purgeRecordPath is the system-bucket path of the record of one version (the object name is hashed: it can hold
/// any character and be long).
pub fn purgeRecordPath(bucket: &str, object: &str, versionID: &str) -> String {
    let h = hex::encode(Sha256::digest(object.as_bytes()));
    format!("{}{}/{}", purgeRecordPrefix(bucket), h, versionID)
}

/// creationBarred reports whether a delete is a replicated creation of a marker with an addressable VersionID, the
/// only request the barrier can reject. The null version is excluded: its ID is reused by later null markers.
pub fn creationBarred(opts: &ObjectOptions) -> bool {
    opts.ReplicationRequest && opts.DeleteMarker && !opts.VersionID.is_empty() && opts.VersionID != nullVersionID
}

/// recordsPurge reports whether the result of a delete is the physical removal of a delete marker that the barrier
/// must remember: a purge (see `ObjectOptions::isVersionPurge`) that removed a marker and is not a pending purge
/// still waiting for its replication.
pub fn recordsPurge(purge: bool, res: &ObjectInfo) -> bool {
    let pending = res.VersionPurgeStatus == *replication::VersionPurgePending || res.VersionPurgeStatus == *replication::VersionPurgeFailed;
    purge && res.DeleteMarker && !pending
}

/// keepsBarrier reports whether a purge is recorded: the bucket is configured for replication, or the purge came in
/// as a replication request (its sender may create the marker again).
pub fn keepsBarrier(configured: bool, received: bool) -> bool {
    configured || received
}

fn unixNanos() -> i64 {
    chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
}

impl erasureServerPools {
    /// deleteObjectWithBarrier is `DeleteObject_locked` plus the purge barrier. The caller holds the object lock.
    pub(crate) async fn deleteObjectWithBarrier(&self, ctx: &Ctx, bucket: &str, object: &str, opts: ObjectOptions) -> Result<ObjectInfo> {
        if creationBarred(&opts) {
            match self.purgeRecordExists(ctx, bucket, object, &opts.VersionID).await {
                Ok(true) => return Ok(barredCreation(object, &opts)),
                Ok(false) => {}
                Err(err) => return Err(err),
            }
        }
        let (purge, versionID, received) = (opts.isVersionPurge(), opts.VersionID.clone(), opts.ReplicationRequest);
        let res = self.DeleteObject_locked(ctx, bucket, object, opts).await;
        if let Ok(oi) = &res
            && recordsPurge(purge, oi) {
                self.writePurgeRecord(ctx, bucket, object, (&versionID, received)).await;
            }
        res
    }

    async fn purgeRecordExists(&self, ctx: &Ctx, bucket: &str, object: &str, versionID: &str) -> Result<bool> {
        match readConfig(ctx, self, &purgeRecordPath(bucket, object, versionID)).await {
            Ok(_) => Ok(true),
            Err(err) if s3lite_errkit::has(&err, &ConfigError::NotFound) => Ok(false),
            Err(err) => Err(err),
        }
    }

    /// writePurgeRecord remembers the purge of a marker of a replicated bucket: one with a replication configuration,
    /// or one that received the purge as a replication request (the target of a one-way bucket replication has no
    /// configuration, yet it is the side a late creation arrives at). The purge is committed already, so a failure is
    /// logged, not returned.
    async fn writePurgeRecord(&self, ctx: &Ctx, bucket: &str, object: &str, purged: (&str, bool)) {
        let (versionID, received) = purged;
        match getReplicationConfig(self.deps.buckets, ctx, bucket).await {
            Ok(cfg) if keepsBarrier(cfg.is_some(), received) => {}
            Ok(_) => return,
            Err(err) => return replLogIf(ctx, err, &[]),
        }
        let rec = purgeRecord::new(object, versionID, unixNanos());
        if let Err(err) = saveConfig(ctx, self, &purgeRecordPath(bucket, object, versionID), &rec.encode()).await {
            replLogIf(ctx, err, &[]);
        }
    }
}

/// barredCreation is the answer to a creation that the barrier rejected: done, with the identity of the marker.
fn barredCreation(object: &str, opts: &ObjectOptions) -> ObjectInfo {
    ObjectInfo {
        Name: decodeDirObject(object),
        VersionID: opts.VersionID.clone(),
        DeleteMarker: true,
        ModTime: opts.MTime,
        ..Default::default()
    }
}

/// sweepPurgedMarkers is one pass of the residue heal over every bucket; the scanner leader runs it once per cycle.
pub async fn sweepPurgedMarkers(ctx: &Ctx, z: &erasureServerPools) {
    let buckets = match z.ListBuckets(ctx, BucketOptions::default()).await {
        Ok(b) => b,
        Err(err) => return replLogIf(ctx, err, &[]),
    };
    for b in buckets.iter() {
        if ctx.is_cancelled() {
            return;
        }
        sweepBucketRecords(ctx, z, &b.Name).await;
    }
}

async fn sweepBucketRecords(ctx: &Ctx, z: &erasureServerPools, bucket: &str) {
    let prefix = purgeRecordPrefix(bucket);
    let mut marker = String::new();
    loop {
        let args = ListObjectsArgs { bucket: ObjectLayer::sys_dirs(z).meta(), prefix: &prefix, marker: &marker, delimiter: "", maxKeys: maxObjectList as i32 };
        let Ok(page) = ObjectLayer::ListObjects(z, ctx, args).await else {
            return;
        };
        for o in page.Objects.iter() {
            sweepRecord(ctx, z, bucket, &o.Name).await;
        }
        if !page.IsTruncated {
            return;
        }
        marker = page.NextMarker.clone();
    }
}

async fn sweepRecord(ctx: &Ctx, z: &erasureServerPools, bucket: &str, path: &str) {
    let Ok(buf) = readConfig(ctx, z, path).await else { return };
    let Ok(rec) = purgeRecord::decode(&buf) else { return };
    match rec.action(unixNanos()) {
        sweepAction::Keep => {}
        sweepAction::Reclaim => {
            let _ = deleteConfig(ctx, z, path).await;
        }
        sweepAction::Verify => verifyPurged(ctx, z, bucket, path, rec).await,
    }
}

/// verifyPurged looks, under the object lock, for copies of the purged marker on any drive of any pool. Where there
/// are some, the heal is queued again; when there are none the record is marked confirmed.
async fn verifyPurged(ctx: &Ctx, z: &erasureServerPools, bucket: &str, path: &str, mut rec: purgeRecord) {
    let lk = z.NewObjectNSLock(bucket, &rec.object);
    let Ok(lkctx) = lk.GetLock(ctx, &z.deps.operation_timeout).await else { return };
    let mut gone = true;
    for pool in z.serverPools.iter() {
        let set = pool.getHashedSet(&rec.object);
        let (absent, _) = set.confirmVersionAbsent(&lkctx.Context(), bucket, &rec.object, &rec.versionID).await;
        if !absent {
            set.addPartial(bucket, &rec.object, &rec.versionID);
            gone = false;
        }
    }
    if gone {
        rec.confirmed = true;
        if let Err(err) = saveConfig(ctx, z, path, &rec.encode()).await {
            replLogIf(ctx, err, &[]);
        }
    }
    lk.Unlock(lkctx);
}
