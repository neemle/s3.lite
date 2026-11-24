//! The heal of the failed objects a node saved: an entry of a delete marker is healed, the entries of an object that is gone and of a
//! bucket that is gone are dropped.
use crate::bed::pool_of;
use crate::delete_run::delete_task;
use crate::object_run::DATA;
use crate::prelude::*;
use crate::replication::{Replication, SOURCE};
use std::time::Duration;
use tokio::sync::mpsc::channel;

type Task = Box<dyn ReplicationWorkerOperation>;

fn entry(bucket: &str, object: &str) -> MRFReplicateEntry {
    MRFReplicateEntry { bucket: bucket.to_string(), object: object.to_string(), retry_count: 1, ..Default::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_entry_of_a_delete_marker_is_healed_and_the_entries_of_what_is_gone_are_dropped() {
    let replication = Replication::start("mrf-heal").await;
    replication.put("obj", DATA).await;
    replication.wait_for_status("obj", "COMPLETED").await;
    let marker = delete_task(&replication, "obj", "").await;
    let pool = pool_of(&replication.server);
    let (worker, mut tasks) = channel::<Task>(100);
    *pool.workers.write() = vec![worker];

    let mut entries = MRFReplicateEntries { version: 1, ..Default::default() };
    entries.entries.insert(marker.deleted_object.delete_marker_version_id.clone(), entry(SOURCE, "obj"));
    entries.entries.insert("00000000-0000-4000-8000-0000000000ff".to_string(), entry(SOURCE, "no-such-object"));
    entries.entries.insert("00000000-0000-4000-8000-0000000000fe".to_string(), entry("no-such-bucket", "obj"));
    pool.persist_to_drive(&Ctx::background(), entries).await;
    pool.queue_mrf_heal().await;
    let task = tokio::time::timeout(Duration::from_secs(30), tasks.recv()).await.expect("the marker is queued for the heal").expect("the queue is open");
    assert!(task.as_any().downcast_ref::<DeletedObjectReplicationInfo>().is_some_and(|deletion| deletion.deleted_object.object_name == "obj"));
}
