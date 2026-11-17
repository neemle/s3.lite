//! The answer of DeleteObjects and what follows it: the Deleted / Error lists (quiet mode drops the first), the replication
//! of the deletes that the rules selected, one event per deleted object and the sweep of the tiered copies.
use crate::convert::non_empty;
use crate::delete_multi::{Batch, Slot};
use crate::read::access_event;
use crate::reply::Sink;
use s3lite_kernel::domain::kernel::objnames::isDirObject;
use s3lite_services::cmd::{scheduleReplicationDelete, sendEventTo, DeletedObject, DeletedObjectReplicationInfo, ReplicateIncomingDelete};
use s3lite_services::internal::bucket::replication;
use s3lite_services::internal::event;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::xl_consts::nullVersionID;
use s3s::dto::{DeleteObjectsOutput, DeletedObject as Entry};
use s3s::S3Response;
use std::sync::PoisonError;

/// The reply, then the follow-ups of the deletes that went through.
pub(crate) async fn answer(batch: &Batch) -> S3Response<DeleteObjectsOutput> {
    let (deleted, errors, events) = entries(batch);
    follow_up(batch, &events).await;
    let out = DeleteObjectsOutput {
        deleted: (!batch.quiet && !deleted.is_empty()).then_some(deleted),
        errors: (!errors.is_empty()).then_some(errors),
        ..Default::default()
    };
    S3Response::new(out)
}

/// One entry per object of the request; the ones the request repeats are answered but announced once.
fn entries(batch: &Batch) -> (Vec<Entry>, Vec<s3s::dto::Error>, Vec<DeletedObject>) {
    let (mut deleted, mut errors, mut events) = (Vec::new(), Vec::new(), Vec::new());
    for (index, slot) in batch.slots.iter().enumerate() {
        let asked = &batch.requested[index];
        // Storage normalizes a directory to the null version; the answer keeps the caller's version identity.
        let dir = isDirObject(&asked.ObjectName);
        match slot {
            Slot::Failed(err) => errors.push(restored(err.clone(), dir, &asked.VersionID)),
            Slot::Done(done) => {
                let mut done = done.clone();
                if dir {
                    done.VersionID = asked.VersionID.clone();
                }
                deleted.push(entry(&done));
                if !batch.duplicates.contains_key(&index) {
                    events.push(done);
                }
            }
        }
    }
    (deleted, errors, events)
}

fn restored(mut err: s3s::dto::Error, dir: bool, version: &str) -> s3s::dto::Error {
    if dir {
        err.version_id = non_empty(version);
    }
    err
}

fn entry(done: &DeletedObject) -> Entry {
    Entry {
        delete_marker: done.DeleteMarker.then_some(true),
        delete_marker_version_id: non_empty(&done.DeleteMarkerVersionID),
        key: non_empty(&done.ObjectName),
        version_id: non_empty(&done.VersionID),
    }
}

/// Replication and the event of every deleted object, then the sweep of the tiered copies of the successful deletes.
async fn follow_up(batch: &Batch, events: &[DeletedObject]) {
    for done in events.iter().filter(|d| !d.ObjectName.is_empty()) {
        if batch.rules.replicate {
            schedule(batch, done);
        }
        announce(batch, done).await;
    }
    sweep(batch);
}

/// A delete (marker) or version purge that the replication rules selected is queued for the targets.
fn schedule(batch: &Batch, done: &DeletedObject) {
    let pending = done.DeleteMarkerReplicationStatus() == *replication::Pending
        || done.VersionPurgeStatus() == *replication::VersionPurgePending;
    if !pending {
        return;
    }
    let mut done = done.clone();
    if isDirObject(&done.ObjectName) && done.VersionID.is_empty() {
        done.VersionID = nullVersionID.to_string(); // re-add the null id
    }
    let info = DeletedObjectReplicationInfo {
        DeletedObject: done,
        Bucket: batch.bucket.clone(),
        EventType: ReplicateIncomingDelete.to_string(),
        ..Default::default()
    };
    scheduleReplicationDelete(&batch.cx.state.repl, &batch.cx.ctx, info, batch.cx.objects.clone());
}

/// ObjectRemoved:Delete, or ObjectRemoved:DeleteMarkerCreated (with the version of the marker).
async fn announce(batch: &Batch, done: &DeletedObject) {
    let mut oi = ObjectInfo {
        Name: done.ObjectName.clone(),
        VersionID: done.VersionID.clone(),
        DeleteMarker: done.DeleteMarker,
        ..Default::default()
    };
    let mut name = event::ObjectRemovedDelete;
    if oi.DeleteMarker {
        oi.VersionID = done.DeleteMarkerVersionID.clone();
        name = event::ObjectRemovedDeleteMarkerCreated;
    }
    let mut sink = Sink::default();
    sendEventTo(batch.cx.state, access_event(&batch.cx, &batch.bucket, name, (&oi, &mut sink.headers)).await);
}

/// Cleans up the transitioned objects of the deletes that succeeded from the remote tier.
fn sweep(batch: &Batch) {
    let mut sweepers = batch.sweepers.lock().unwrap_or_else(PoisonError::into_inner);
    for (index, sweeper) in sweepers.iter_mut().enumerate() {
        let failed = matches!(batch.slots[index], Slot::Failed(_));
        if let Some(sweeper) = sweeper.as_mut().filter(|_| !failed) {
            sweeper.Sweep(&batch.cx.state.ilm);
        }
    }
}
