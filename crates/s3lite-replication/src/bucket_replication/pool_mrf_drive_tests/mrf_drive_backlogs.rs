use super::*;

#[tokio::test]
async fn the_backlog_of_a_node_is_written_to_its_drive_and_read_back_from_it() {
    let drive = Arc::new(BacklogDrive::default());
    let node = node(Arc::new(SourceObjects::default()), drive.clone());
    let (volume, path) = node.pool.mrf_location();

    node.pool.save_mrf_entries(&Ctx::background(), &backlog(VERSION)).await;

    assert_eq!(*drive.writes.lock().unwrap(), vec![format!("{volume}|{path}")], "one file per save, in the system metadata of the drive");
    let written = drive.holds(&volume, &path).expect("the backlog of the node is on its drive");
    let mut head = vec![0u8; 4];
    head[0..2].copy_from_slice(&(MRF_META_FORMAT as u16).to_le_bytes());
    head[2..4].copy_from_slice(&(MRF_META_VERSION as u16).to_le_bytes());
    assert_eq!(&written[0..4], &head[..], "the file starts with the format and the version this node reads");

    let read_back = node.pool.load_mrf().await;
    assert_eq!(read_back.version, MRF_META_VERSION, "the version of the file is kept");
    let kept = read_back.entries.get(VERSION).expect("the version of the entry is its key");
    assert_eq!((kept.bucket.as_str(), kept.object.as_str(), kept.retry_count), (BUCKET, OBJECT, 1), "the entry comes back as it was written");
    assert_eq!(*drive.removes.lock().unwrap(), vec![format!("{volume}|{path}")], "the file is taken away once it has been read");
    assert!(drive.holds(&volume, &path).is_none(), "so the same version is never healed twice");
    node.pool.ctx.cancel();
}

#[tokio::test]
async fn a_drive_that_refuses_the_backlog_leaves_the_node_without_one() {
    let drive = Arc::new(BacklogDrive::default());
    drive.refusing.store(1, Ordering::SeqCst);
    let node = node(Arc::new(SourceObjects::default()), drive.clone());
    let (volume, path) = node.pool.mrf_location();

    node.pool.save_mrf_entries(&Ctx::background(), &backlog(VERSION)).await;

    assert!(drive.writes.lock().unwrap().is_empty(), "a drive that refuses the file wrote nothing");
    assert!(drive.holds(&volume, &path).is_none(), "so the node has no backlog file on it");
    assert_eq!(node.pool.stats.mrf_stats.last_failed_count.load(Ordering::SeqCst), 1, "the node still reports the entries it tried to save");
    node.pool.ctx.cancel();
}

#[tokio::test]
async fn a_drive_that_does_not_answer_holds_no_backlog_for_the_node() {
    let drive = Arc::new(BacklogDrive::default());
    let node = node(Arc::new(SourceObjects::default()), drive.clone());
    let (volume, path) = node.pool.mrf_location();
    drive.put(&volume, &path, backlog_file(&backlog(VERSION)));
    drive.unreadable.store(true, Ordering::SeqCst);

    assert!(node.pool.load_mrf().await.entries.is_empty(), "a drive that cannot be read is no backlog");
    assert!(drive.holds(&volume, &path).is_some(), "the file stays on the drive for the next look");
    assert!(drive.removes.lock().unwrap().is_empty(), "a drive that did not answer is not asked to remove anything");
    node.pool.ctx.cancel();
}

#[tokio::test]
async fn a_backlog_file_this_node_cannot_read_is_left_on_the_drive() {
    let drive = Arc::new(BacklogDrive::default());
    let node = node(Arc::new(SourceObjects::default()), drive.clone());
    let (volume, path) = node.pool.mrf_location();
    drive.put(&volume, &path, b"not a backlog file at all".to_vec());

    assert!(node.pool.load_mrf().await.entries.is_empty(), "bytes this node cannot read are no backlog");
    assert!(drive.holds(&volume, &path).is_some(), "a file this node cannot read is not taken away");
    assert!(drive.removes.lock().unwrap().is_empty(), "and nothing is removed from the drive");
    node.pool.ctx.cancel();
}

#[tokio::test]
async fn the_backlog_of_a_drive_is_healed_for_the_version_the_source_still_holds() {
    let objects = Arc::new(SourceObjects::default());
    objects.store(version("PENDING"), b"report");
    let drive = Arc::new(BacklogDrive::default());
    let node = node(objects.clone(), drive.clone());
    let (volume, path) = node.pool.mrf_location();

    node.pool.save_mrf_entries(&Ctx::background(), &backlog(VERSION)).await;
    assert_eq!(drive.writes.lock().unwrap().len(), 1, "the failed version was written to the drive");

    node.pool.queue_mrf_heal().await;

    let taken = taken(&node).await;
    let healed = taken.as_any().downcast_ref::<ReplicateObjectInfo>().expect("the heal of a version is a replication of that version");
    assert_eq!((healed.bucket.as_str(), healed.name.as_str(), healed.version_id.as_str()), (BUCKET, OBJECT, VERSION), "the version on the drive is the version healed");
    assert_eq!(healed.event_type, REPLICATE_HEAL, "a version whose replication failed is healed, not copied as a new one");
    assert_eq!(healed.retry_count, 1, "the retry the backlog kept is carried to the worker");
    assert_eq!(*objects.lookups.lock().unwrap(), vec![format!("{BUCKET}|{OBJECT}|{VERSION}")], "the source is asked whether it still holds the version");
    assert_eq!(*drive.removes.lock().unwrap(), vec![format!("{volume}|{path}")], "the file of the backlog is taken away once it has been read");
    node.pool.ctx.cancel();
}

#[tokio::test]
async fn a_failed_marker_the_source_refuses_with_a_405_is_still_healed() {
    let objects = Arc::new(SourceObjects::default());
    let mut marker = version("PENDING");
    marker.delete_marker = true;
    objects.store(marker, b"");
    objects.refused_markers.lock().unwrap().insert(OBJECT.to_string());
    let drive = Arc::new(BacklogDrive::default());
    let node = node(objects.clone(), drive.clone());

    node.pool.save_mrf_entries(&Ctx::background(), &backlog(VERSION)).await;
    node.pool.queue_mrf_heal().await;

    let taken = taken(&node).await;
    let deleted = taken.as_any().downcast_ref::<DeletedObjectReplicationInfo>().expect("the heal of a delete marker is a replicated delete");
    assert_eq!(deleted.deleted_object.delete_marker_version_id, VERSION, "the marker still missing at the target is named");
    assert_eq!(deleted.event_type, REPLICATE_HEAL_DELETE, "a marker is healed as a delete, not as a version");
    node.pool.ctx.cancel();
}

#[tokio::test]
async fn a_stop_this_node_cannot_read_at_the_moment_does_not_drop_a_failed_object() {
    let drive = Arc::new(BacklogDrive::default());
    let node = node(Arc::new(SourceObjects::default()), drive);
    node.pool.mrf_stop.sender.try_send(()).unwrap();
    let stop_is_locked = node.pool.mrf_stop.receiver.lock().await;

    node.pool.queue_mrf_save(entry(VERSION, 1));
    drop(stop_is_locked);

    let kept = node.pool.mrf_save.receiver.lock().await.try_recv().expect("the entry reached the backlog although the stop could not be read");
    assert_eq!(kept.version_id, VERSION);
    assert_eq!(node.pool.stats.mrf_stats.total_dropped_count.load(Ordering::SeqCst), 0, "an entry that is queued is never counted as dropped");
    node.pool.ctx.cancel();
}
