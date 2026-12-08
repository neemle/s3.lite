//! What a data movement asks of the drives and of the listing that feeds it: the error of a context that ended,
//! the version key a migration writes, the proof of absence the drives give, the metadata a move carries over,
//! the listing options a movement hands its workers, and which failures mean the version is simply gone.
use super::super::*;
use super::context_migration::{context_error, tally_readings};
use crate::prelude::*;
use s3lite_ctx::Ctx;
use std::collections::HashSet;

#[test]
fn a_running_context_has_no_error_and_a_cancelled_one_answers_with_the_cancellation() {
    let running = Ctx::default();
    assert!(context_error(&running).is_none(), "a context that is running is the reference's nil context error");

    let ended = Ctx::default();
    ended.cancel();
    let err = context_error(&ended).expect("a cancelled context has an error");
    assert!(s3lite_ctx::is_canceled(&err), "{err}");
}

#[test]
fn the_version_key_of_a_migration_is_the_null_version_for_an_empty_or_a_null_id() {
    assert_eq!(migration_version_key(""), NULL_VERSION_ID);
    assert_eq!(migration_version_key(NULL_VERSION_ID), NULL_VERSION_ID);
    assert_eq!(migration_version_key("3f2a"), "3f2a");
}

#[test]
fn the_versions_a_drive_holds_leave_the_absent_set_and_an_offline_drive_only_counts() {
    let mut absent = HashSet::from(["null".to_string(), "v1".to_string(), "v2".to_string()]);
    let held = vec![
        FileInfo { version_id: "v1".to_string(), ..Default::default() },
        FileInfo { version_id: String::new(), ..Default::default() },
    ];

    let offline = tally_readings(
        vec![DriveReading::Readable(held), DriveReading::Offline, DriveReading::Offline],
        &mut absent,
        ObjectRef::new("bkt", "dir/obj"),
    )
    .expect("every drive answered or stayed offline");

    assert_eq!(offline, 2, "an offline drive takes no part in the proof");
    assert_eq!(absent, HashSet::from(["v2".to_string()]), "a drive that holds v1 and the null version proves neither absent");
}

#[test]
fn a_drive_whose_metadata_cannot_be_trusted_ends_the_tally_with_the_error_of_the_object_it_was_read_for() {
    let mut absent = HashSet::from(["v1".to_string()]);

    let err = tally_readings(
        vec![DriveReading::Failed(anyhow::Error::new(ErasureError::ReadQuorum))],
        &mut absent,
        ObjectRef::new("bkt", "dir/obj"),
    )
    .expect_err("an untrusted drive is not a tally");

    assert!(is_err_read_quorum(&err), "{err}");
    assert!(format!("{err}").ends_with("bkt/dir/obj"), "the object the drives were read for travels with the failure: {err}");
    assert_eq!(absent, HashSet::from(["v1".to_string()]), "nothing was removed before the failure");
}

#[test]
fn the_metadata_of_a_move_keeps_the_revision_of_the_tags_and_replaces_their_read_form() {
    let read = ObjectInfo {
        user_defined: HashMap::from([
            ("content-type".to_string(), "text/plain".to_string()),
            (s3lite_pools_tag_key(), "a=1".to_string()),
        ]),
        user_tags: "b=2".to_string(),
        ..Default::default()
    };

    let moved = migration_object_metadata(&read);

    assert_eq!(moved.get("content-type").map(String::as_str), Some("text/plain"));
    assert_eq!(moved.get(&s3lite_pools_tag_key()).map(String::as_str), Some("b=2"), "the tags of the object are written as the reader showed them");
    assert_eq!(read.user_defined.get(&s3lite_pools_tag_key()).map(String::as_str), Some("a=1"), "the reader's map is not touched");

    let untagged = ObjectInfo { user_defined: HashMap::from([(s3lite_pools_tag_key(), "a=1".to_string())]), ..Default::default() };
    let moved = migration_object_metadata(&untagged);
    assert!(!moved.contains_key(&s3lite_pools_tag_key()), "an object with no tags keeps no tag entry");
}

fn s3lite_pools_tag_key() -> String {
    crate::internal::http::AMZ_OBJECT_TAGGING.to_string()
}

#[tokio::test]
async fn the_listing_of_a_movement_walks_the_whole_path_and_hands_every_entry_it_resolved_to_the_workers() {
    let seen = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
    let callback = {
        let seen = seen.clone();
        Arc::new(move |entry: MetaCacheEntry| {
            let seen = seen.clone();
            Box::pin(async move { seen.lock().push(entry.name) }) as futures::future::BoxFuture<'static, ()>
        })
    };
    let mut options = data_movement_listing(Vec::new(), "photos", "archive/2024", 2, callback);

    assert_eq!((options.bucket.as_str(), options.path.as_str()), ("photos", "archive/2024"));
    assert!(options.recursive, "a movement walks the whole prefix");
    assert_eq!(options.min_disks, 2, "the listing needs the quorum of the set it reads");
    assert!(options.agreed.is_some() && options.partial.is_some(), "both the agreed and the disagreeing answers go to the workers");

    let entry = |name: &str| MetaCacheEntry { name: name.to_string(), ..Default::default() };
    if let Some(agreed) = options.agreed.as_mut() {
        agreed(entry("archive/2024/a.jpg")).await;
    }
    if let Some(partial) = options.partial.as_mut() {
        let mut none = MetaCacheEntries::default();
        partial(&mut none, &[]).await;
        let mut one_dir = MetaCacheEntries(vec![entry("archive/2024/"), entry("archive/2024/")]);
        partial(&mut one_dir, &[]).await;
    }

    assert_eq!(seen.lock().as_slice(), &["archive/2024/a.jpg".to_string(), "archive/2024/".to_string()][..], "an entry all drives agree on and a directory a quorum of them hold reach the workers; nothing resolved does not");
}

#[test]
fn a_version_that_is_gone_or_that_a_client_wrote_over_is_not_a_failure_of_the_move() {
    for gone in [
        anyhow::Error::from(ObjectNotFound::default()),
        anyhow::Error::from(VersionNotFound::default()),
        anyhow::Error::new(StorageError::FileNotFound),
        anyhow::Error::new(StorageError::FileVersionNotFound),
        anyhow::Error::new(DataMovementOverwriteErr::default()),
    ] {
        assert!(is_gone_or_overwritten(&gone), "{gone} is a version that is no longer there to move");
    }
    let other = anyhow::Error::new(ErasureError::ReadQuorum);
    assert!(!is_gone_or_overwritten(&other), "{other} is a failure of the move itself");
}