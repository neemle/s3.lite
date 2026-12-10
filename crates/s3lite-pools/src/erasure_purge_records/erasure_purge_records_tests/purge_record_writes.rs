use super::*;

#[test]
fn a_record_keeps_every_field_it_writes_and_a_body_that_is_not_a_record_is_an_error() {
    let record = PurgeRecord::new("photos/one.jpg", "aaaa-bbbb", 1_700_000_000_000_000_000);
    assert!(!record.confirmed, "a fresh record has not seen every drive without the version");
    let body = record.encode();
    assert_eq!(PurgeRecord::decode(&body).unwrap(), record, "the body round-trips");
    // the field names on disk are the reference ones: a reader of the older node must find them
    let text = String::from_utf8(body.clone()).unwrap();
    for name in ["\"object\"", "\"versionId\"", "\"purgedAt\"", "\"confirmed\""] {
        assert!(text.contains(name), "{name} is written as {text}");
    }
    assert!(PurgeRecord::decode(b"not a record").is_err(), "a broken body is an error, not a default record");
    assert!(PurgeRecord::decode(&[]).is_err(), "no body at all is an error");
}

#[test]
fn the_sweeper_verifies_an_unconfirmed_record_and_reclaims_a_confirmed_one_only_after_the_retention() {
    let purged_at = 1_700_000_000_000_000_000;
    let unconfirmed = PurgeRecord { purged_at, ..PurgeRecord::new("o", "v", purged_at) };
    // an unconfirmed record is never reclaimed: its heal has not converged
    assert_eq!(unconfirmed.action(purged_at), SweepAction::Verify);
    assert_eq!(unconfirmed.action(purged_at + RETENTION_NANOS * 4), SweepAction::Verify);

    let confirmed = PurgeRecord { confirmed: true, ..unconfirmed.clone() };
    assert_eq!(confirmed.action(purged_at), SweepAction::Keep, "the record was just written");
    // the retention is exclusive: exactly at the horizon the record still rejects a late creation
    assert_eq!(confirmed.action(purged_at + RETENTION_NANOS), SweepAction::Keep);
    assert_eq!(confirmed.action(purged_at + RETENTION_NANOS + 1), SweepAction::Reclaim, "one nanosecond later it is gone");
    // a record whose clock ran ahead of the caller is not reclaimed by an underflow
    assert_eq!(confirmed.action(purged_at - RETENTION_NANOS), SweepAction::Keep);
}

#[test]
fn the_records_of_a_bucket_live_under_its_system_prefix_and_the_object_name_is_hashed() {
    assert_eq!(purge_record_prefix("data"), "buckets/data/.purged-markers/");
    let path = purge_record_path("data", "a/b c#d", "v-1");
    assert!(path.starts_with("buckets/data/.purged-markers/"), "{path}");
    let hashed = path.trim_start_matches("buckets/data/.purged-markers/");
    let (name_hash, version_id) = hashed.split_once('/').expect("the hash and the version id");
    assert_eq!(version_id, "v-1", "the version the record answers for names the record");
    assert_eq!(name_hash.len(), 64, "the object name is a sha256 hex digest: it can hold any character");
    assert_eq!(name_hash, hex::encode(sha2::Sha256::digest(b"a/b c#d")));
    // a different object of the same version is a different record, and so is another version of one object
    assert_ne!(path, purge_record_path("data", "a/b c#e", "v-1"));
    assert_ne!(path, purge_record_path("data", "a/b c#d", "v-2"));
    assert_ne!(path, purge_record_path("other", "a/b c#d", "v-1"));
}

#[test]
fn only_a_replicated_creation_of_an_addressable_marker_can_be_rejected() {
    assert!(!creation_barred(&options(true, false, "v-1")), "an ordinary delete is not a replicated creation");
    assert!(!creation_barred(&options(false, true, "v-1")), "a replicated delete of an object, not a marker");
    assert!(!creation_barred(&options(true, true, "")), "the latest marker has no version to answer for");
    assert!(!creation_barred(&options(true, true, NULL_VERSION_ID)), "the null id is reused by later null markers");
    assert!(creation_barred(&options(true, true, "v-1")), "a replicated marker creation with its own VersionID");
}

#[test]
fn a_purge_is_recorded_only_when_the_marker_is_really_gone() {
    assert!(!records_purge(false, &marker_info(&replication::VersionPurgeStatusType::default())), "not a purge at all");
    let object = ObjectInfo { delete_marker: false, ..Default::default() };
    assert!(!records_purge(true, &object), "a purge of a version that is not a marker leaves no barrier");
    // a purge still waiting for its replication may still bring the marker back: the barrier is written later
    assert!(!records_purge(true, &marker_info(&replication::VERSION_PURGE_PENDING)));
    assert!(!records_purge(true, &marker_info(&replication::VERSION_PURGE_FAILED)));
    assert!(records_purge(true, &marker_info(&replication::VERSION_PURGE_COMPLETE)));
    assert!(records_purge(true, &marker_info(&replication::VersionPurgeStatusType::default())), "no replication involved");
}

#[test]
fn the_barrier_is_kept_by_a_replication_configuration_or_by_a_received_purge() {
    assert!(!keeps_barrier(false, false), "a bucket that replicates nothing needs no record");
    assert!(keeps_barrier(true, false), "a replicated bucket records every purge");
    assert!(keeps_barrier(false, true), "the target of a one-way replication has no configuration yet it is the side a late creation arrives at");
    assert!(keeps_barrier(true, true));
}

#[test]
fn a_rejected_creation_is_answered_as_done_with_the_identity_of_the_marker() {
    let mut options = options(true, true, "v-9");
    options.m_time = Timestamp::from_unix(1_700_000_000, 0).unwrap();
    let answer = barred_creation("dir/inner__XLDIR__", &options);
    assert!(answer.delete_marker, "the answer is a marker");
    assert_eq!(answer.version_id, "v-9", "the caller learns which version it did not write");
    assert_eq!(answer.name, "dir/inner/", "the encoded name is decoded back for the answer");
    assert_eq!(answer.mod_time, options.m_time, "the marker keeps the time the creation asked for");
    assert!(answer.e_tag.is_empty() && answer.size == 0, "a marker carries no contents");
}

#[test]
fn the_purge_time_is_a_unix_time_in_nanoseconds() {
    let first = unix_nanos();
    assert!(first > 1_700_000_000_000_000_000, "{first} is nanoseconds, not seconds");
    assert!(unix_nanos() >= first, "two reads of the clock do not go back");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_a_peer_sent_is_remembered_and_the_late_creation_of_that_marker_is_answered_as_done() {
    let (pools, _) = writable_pools(1, 4);
    write_version(&pools, WRITABLE_BUCKET, RECORDED).await;
    let marker = hide(&pools, WRITABLE_BUCKET, RECORDED).await;

    let removed = purge(&pools, WRITABLE_BUCKET, RECORDED, &marker.version_id, true).await.expect("the purge of the marker a peer sent");
    assert!(removed.delete_marker, "the version the peer purged was a delete marker");

    let record = stored_record(&pools, WRITABLE_BUCKET, RECORDED, &marker.version_id).await.expect("a purge that a peer can undo is remembered");
    assert_eq!((record.object.as_str(), record.version_id.as_str(), record.confirmed), (RECORDED, marker.version_id.as_str(), false), "the record names the version and waits for the sweeper to confirm it");
    assert!(record.purged_at > 0 && record.purged_at <= unix_nanos(), "the record carries the time of the purge, which starts the retention");

    let answered = pools.delete_object_with_barrier(&Ctx::background(), WRITABLE_BUCKET, RECORDED, creation(&marker.version_id)).await.expect("the late creation is answered, not refused");
    assert!(answered.delete_marker && answered.version_id == marker.version_id && answered.name == RECORDED, "the barrier answers the creation with the identity of the marker it refused: {answered:?}");

    let listed = versions_of(&pools, RECORDED).await;
    assert_eq!(listed.iter().filter(|entry| entry.delete_marker).count(), 0, "the refused creation wrote no marker on any drive: {listed:?}");
    assert_eq!(listed.len(), 1, "only the version the client wrote is left: {listed:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_nothing_can_bring_back_leaves_no_record_and_a_creation_the_barrier_has_not_seen_is_made() {
    let (pools, _) = writable_pools(1, 4);
    write_version(&pools, WRITABLE_BUCKET, RECORDED).await;
    let marker = hide(&pools, WRITABLE_BUCKET, RECORDED).await;

    // the bucket carries no replication set and the purge came from a client: nothing can bring the marker back
    let removed = purge(&pools, WRITABLE_BUCKET, RECORDED, &marker.version_id, false).await.expect("the purge of the marker a client asked for");
    assert!(removed.delete_marker, "the purge removed the marker");
    assert!(stored_record(&pools, WRITABLE_BUCKET, RECORDED, &marker.version_id).await.is_none(), "a purge no peer can repeat pays for no barrier");

    let made = pools.delete_object_with_barrier(&Ctx::background(), WRITABLE_BUCKET, FRESH, creation(V_FRESH)).await.expect("a creation of a marker nobody purged is made");
    assert!(made.delete_marker && made.version_id == V_FRESH, "the marker is made with the version it arrived with: {made:?}");
    assert!(stored_record(&pools, WRITABLE_BUCKET, FRESH, V_FRESH).await.is_none(), "a creation is no purge: it leaves no record of its own");

    let listed = versions_of(&pools, FRESH).await;
    assert_eq!(listed.len(), 1, "the creation the barrier let through is on the drives: {listed:?}");
    assert!(listed[0].delete_marker, "it is the marker the peer asked for: {listed:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_barrier_refuses_a_creation_whose_record_the_drives_cannot_answer_for() {
    let unreadable = purge_record_path(WRITABLE_BUCKET, RECORDED, V_BARRIER);
    let (pools, _) = configured_writable_pools(1, 4, move |_, _, drive| {
        drive.raw_read_failure = Some((unreadable.clone(), StorageError::FileCorrupt));
    });

    let error = refused(pools.delete_object_with_barrier(&Ctx::background(), WRITABLE_BUCKET, RECORDED, creation(V_BARRIER)).await);
    assert!(s3lite_errkit::has(&error, &StorageError::FileCorrupt), "the barrier answers with the read failure, it does not guess that the record is absent: {error:#}");
    let listed = versions_of(&pools, RECORDED).await;
    assert!(listed.is_empty(), "a creation the barrier could not judge wrote nothing: {listed:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sweep_confirms_a_purge_no_drive_holds_any_more_and_then_only_keeps_it() {
    let (pools, _) = writable_pools(1, 4);
    write_version(&pools, WRITABLE_BUCKET, RECORDED).await;
    let marker = hide(&pools, WRITABLE_BUCKET, RECORDED).await;
    purge(&pools, WRITABLE_BUCKET, RECORDED, &marker.version_id, true).await.expect("the purge of the marker");
    let written = stored_record(&pools, WRITABLE_BUCKET, RECORDED, &marker.version_id).await.expect("the purge is remembered");

    sweep_purged_markers(&Ctx::background(), &pools).await;

    let confirmed = stored_record(&pools, WRITABLE_BUCKET, RECORDED, &marker.version_id).await.expect("the record of a purge is never dropped by the confirmation");
    assert!(confirmed.confirmed, "every drive of the pool lacks the version, so the heal has converged");
    assert_eq!(confirmed.purged_at, written.purged_at, "the time of the purge, not of the confirmation, starts the retention");

    sweep_purged_markers(&Ctx::background(), &pools).await;
    assert_eq!(stored_record(&pools, WRITABLE_BUCKET, RECORDED, &marker.version_id).await, Some(confirmed), "a confirmed record inside its retention is left exactly as it is");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sweep_reclaims_a_confirmed_record_only_after_its_retention_and_leaves_the_records_it_cannot_use() {
    let (pools, _) = writable_pools(1, 4);
    let (old, recent, unconfirmed_old, damaged) = ("album/old.jpg", "album/recent.jpg", "album/unconfirmed.jpg", "album/damaged.jpg");
    store_record(&pools, WRITABLE_BUCKET, &record_of(old, V_OLD, long_ago(), true)).await;
    store_record(&pools, WRITABLE_BUCKET, &record_of(recent, V_RECENT, unix_nanos() - DAY_NANOS, true)).await;
    store_record(&pools, WRITABLE_BUCKET, &record_of(unconfirmed_old, V_UNCONFIRMED, long_ago(), false)).await;
    let damaged_path = purge_record_path(WRITABLE_BUCKET, damaged, V_DAMAGED);
    save_config(&Ctx::background(), &*pools, &damaged_path, b"not a record").await.expect("a body that is not a record");

    sweep_purged_markers(&Ctx::background(), &pools).await;

    assert!(stored_record(&pools, WRITABLE_BUCKET, old, V_OLD).await.is_none(), "a confirmed record past its retention is reclaimed");
    assert!(stored_record(&pools, WRITABLE_BUCKET, recent, V_RECENT).await.is_some(), "a confirmed record inside its retention still rejects a late creation");
    let healed = stored_record(&pools, WRITABLE_BUCKET, unconfirmed_old, V_UNCONFIRMED).await.expect("age alone never reclaims an unconfirmed record");
    assert!(healed.confirmed, "its version is gone from every drive, so this pass confirms it");
    assert_eq!(read_config(&Ctx::background(), &*pools, &damaged_path).await.expect("a body that is not a record is left for a human").as_slice(), b"not a record".as_slice());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sweep_does_not_confirm_a_purge_while_a_drive_still_holds_the_version() {
    let (pools, _) = writable_pools(1, 4);
    let version = write_version(&pools, WRITABLE_BUCKET, RECORDED).await.version_id;
    store_record(&pools, WRITABLE_BUCKET, &record_of(RECORDED, &version, unix_nanos(), false)).await;

    sweep_purged_markers(&Ctx::background(), &pools).await;

    let left = stored_record(&pools, WRITABLE_BUCKET, RECORDED, &version).await.expect("an unconfirmed record is never dropped");
    assert!(!left.confirmed, "a copy of the version is still on the drives, so the heal has not converged");

    // the copy is gone now: the same record is confirmed by the next pass
    remove_version(&pools, WRITABLE_BUCKET, RECORDED, &version).await;
    sweep_purged_markers(&Ctx::background(), &pools).await;
    assert!(stored_record(&pools, WRITABLE_BUCKET, RECORDED, &version).await.expect("the record stays until its retention ends").confirmed, "with no copy left, the heal has converged");
}
