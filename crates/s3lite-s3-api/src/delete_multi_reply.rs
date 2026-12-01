//! The answer of DeleteObjects and what follows it: the Deleted / Error lists (quiet mode drops the first), the replication
//! of the deletes that the rules selected, one event per deleted object and the sweep of the tiered copies.
use crate::convert::non_empty;
use crate::delete_multi::{Batch, Slot};
use crate::read::access_event;
use crate::reply::Sink;
use s3lite_kernel::domain::kernel::objnames::is_dir_object;
use s3lite_services::cmd::{schedule_replication_delete, send_event_to, DeletedObject, DeletedObjectReplicationInfo, REPLICATE_INCOMING_DELETE};
use s3lite_services::internal::bucket::replication;
use s3lite_services::internal::event;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use s3s::dto::{DeleteObjectsOutput, DeletedObject as Entry};
use s3s::S3Response;
use std::sync::PoisonError;

#[cfg(test)]
mod marker_tests;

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
        let directory = is_dir_object(&asked.object_name);
        match slot {
            Slot::Failed(err) => errors.push(restored(err.clone(), directory, &asked.version_id)),
            Slot::Done { deleted: done, removed_marker_version } => {
                let mut done = done.clone();
                if directory {
                    done.version_id = asked.version_id.clone();
                }
                deleted.push(entry(&done, removed_marker_version.as_deref()));
                if !batch.duplicates.contains_key(&index) {
                    events.push(done);
                }
            }
        }
    }
    (deleted, errors, events)
}

fn restored(mut err: s3s::dto::Error, directory: bool, version: &str) -> s3s::dto::Error {
    if directory {
        err.version_id = non_empty(version);
    }
    err
}

fn entry(done: &DeletedObject, removed_marker_version: Option<&str>) -> Entry {
    Entry {
        delete_marker: (done.delete_marker || removed_marker_version.is_some()).then_some(true),
        delete_marker_version_id: removed_marker_version.map(str::to_owned).or_else(|| non_empty(&done.delete_marker_version_id)),
        key: non_empty(&done.object_name),
        version_id: non_empty(&done.version_id),
    }
}

/// Replication and the event of every deleted object, then the sweep of the tiered copies of the successful deletes.
async fn follow_up(batch: &Batch, events: &[DeletedObject]) {
    for done in events.iter().filter(|deleted| !deleted.object_name.is_empty()) {
        if batch.rules.replicate {
            schedule(batch, done);
        }
        announce(batch, done).await;
    }
    sweep(batch);
}

/// A delete (marker) or version purge that the replication rules selected is queued for the targets.
fn schedule(batch: &Batch, done: &DeletedObject) {
    if let Some(info) = replication_delete(&batch.bucket, done) {
        schedule_replication_delete(&batch.cx.state.repl, &batch.cx.ctx, info, batch.cx.objects.clone());
    }
}

fn replication_delete(bucket: &str, done: &DeletedObject) -> Option<DeletedObjectReplicationInfo> {
    let pending = done.delete_marker_replication_status() == *replication::PENDING
        || done.version_purge_status() == *replication::VERSION_PURGE_PENDING;
    if !pending {
        return None;
    }
    let mut done = done.clone();
    if is_dir_object(&done.object_name) && done.version_id.is_empty() {
        done.version_id = NULL_VERSION_ID.to_string(); // re-add the null id
    }
    Some(DeletedObjectReplicationInfo {
        deleted_object: done,
        bucket: bucket.to_string(),
        event_type: REPLICATE_INCOMING_DELETE.to_string(),
        ..Default::default()
    })
}

/// ObjectRemoved:Delete, or ObjectRemoved:DeleteMarkerCreated (with the version of the marker).
async fn announce(batch: &Batch, done: &DeletedObject) {
    let mut oi = ObjectInfo {
        name: done.object_name.clone(),
        version_id: done.version_id.clone(),
        delete_marker: done.delete_marker,
        ..Default::default()
    };
    let mut name = event::OBJECT_REMOVED_DELETE;
    if oi.delete_marker {
        oi.version_id = done.delete_marker_version_id.clone();
        name = event::OBJECT_REMOVED_DELETE_MARKER_CREATED;
    }
    let mut sink = Sink::default();
    send_event_to(batch.cx.state, access_event(&batch.cx, &batch.bucket, name, (&oi, &mut sink.headers)).await);
}

/// Cleans up the transitioned objects of the deletes that succeeded from the remote tier.
fn sweep(batch: &Batch) {
    let mut sweepers = batch.sweepers.lock().unwrap_or_else(PoisonError::into_inner);
    for (index, sweeper) in sweepers.iter_mut().enumerate() {
        let failed = matches!(batch.slots[index], Slot::Failed(_));
        if let Some(sweeper) = sweeper.as_mut().filter(|_| !failed) {
            sweeper.sweep(&batch.cx.state.ilm);
        }
    }
}
