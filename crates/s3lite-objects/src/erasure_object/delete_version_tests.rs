//! What one delete asks of a drive: the version record a delete builds for a bucket that is
//! versioned, suspended or plain, the size a client is told for a stream that cannot be measured,
//! and which failed replies still prove the bytes were really removed.
use super::*;
use crate::internal::bucket::replication;
use crate::restore_generation_tests::drive;

fn to_delete(name: &str, version_id: &str) -> ObjectToDelete {
    ObjectToDelete { object_v: ObjectV { object_name: name.into(), version_id: version_id.into() }, ..Default::default() }
}

fn versioning(versioned: bool, suspended: bool) -> ObjectOptions {
    ObjectOptions { versioned, version_suspended: suspended, ..Default::default() }
}

#[test]
fn an_explicit_version_is_deleted_exactly_as_it_was_named() {
    let version = version_to_delete(&to_delete("photo.jpg", "3a5f"), 3, &versioning(true, false));
    assert_eq!(version.name, "photo.jpg");
    assert_eq!(version.version_id, "3a5f");
    assert_eq!(version.idx, 3, "the reply of this object must be reported at its own place");
    assert!(!version.deleted, "removing one named version never makes a delete marker");
    assert!(version.mod_time == Timestamp::default(), "a named version is not stamped here");
}

#[test]
fn a_delete_without_a_version_on_a_versioned_bucket_makes_a_new_delete_marker() {
    let version = version_to_delete(&to_delete("photo.jpg", ""), 0, &versioning(true, false));
    assert!(version.deleted, "an unversioned delete on a versioned bucket hides the object behind a marker");
    assert!(!version.version_id.is_empty(), "the marker is its own version of the object");
    assert!(version.mod_time != Timestamp::default(), "the marker carries the time it was made");
    let other = version_to_delete(&to_delete("photo.jpg", ""), 0, &versioning(true, false));
    assert_ne!(version.version_id, other.version_id, "two deletes of one name are two different markers");
}

#[test]
fn a_delete_without_a_version_on_a_suspended_bucket_makes_a_null_delete_marker() {
    let version = version_to_delete(&to_delete("photo.jpg", ""), 0, &versioning(false, true));
    assert!(version.deleted, "a suspended bucket still hides the object behind a marker");
    assert!(version.version_id.is_empty(), "a suspended bucket has one null version, so the marker carries no id");
}

#[test]
fn a_delete_without_a_version_on_a_plain_bucket_removes_the_object_itself() {
    let version = version_to_delete(&to_delete("photo.jpg", ""), 0, &ObjectOptions::default());
    assert!(!version.deleted, "an unversioned bucket has no marker to write");
    assert!(version.version_id.is_empty());
}

#[test]
fn a_prefix_versioning_rule_decides_whether_a_delete_makes_a_marker() {
    let options = ObjectOptions { prefix_enabled_fn: Some(Arc::new(|name: &str| name.starts_with("v/")) as Arc<dyn Fn(&str) -> bool + Send + Sync>), ..Default::default() };
    let versioned = version_to_delete(&to_delete("v/photo.jpg", ""), 0, &options);
    let plain = version_to_delete(&to_delete("photo.jpg", ""), 0, &options);
    assert!(versioned.deleted && !versioned.version_id.is_empty(), "the prefix under versioning gets a marker of its own");
    assert!(!plain.deleted && plain.version_id.is_empty(), "outside the prefix the bucket is not versioned");
}

fn compressed() -> FileInfo {
    FileInfo { metadata: HashMap::from([(format!("{RESERVED_METADATA_PREFIX}compression"), "s2compress".to_string())]), ..Default::default() }
}

#[test]
fn a_size_the_client_declared_is_the_size_it_gets_back() {
    assert_eq!(logical_size(120, 90, &FileInfo::default(), false), 120);
    assert_eq!(logical_size(0, 90, &FileInfo::default(), true), 0, "an empty object is empty encrypted as well");
}

#[test]
fn a_compressed_stream_reports_nothing_it_does_not_know() {
    assert_eq!(logical_size(-1, 90, &compressed(), false), -1, "the bytes written are compressed, not what the client sent");
}

#[test]
fn an_encrypted_stream_reports_the_plaintext_size_its_ciphertext_came_from() {
    assert_eq!(logical_size(-1, 90, &FileInfo::default(), true), sio::decrypted_size(90).expect("90 bytes can hold one package") as i64);
}

#[test]
fn an_encrypted_size_that_cannot_be_a_ciphertext_stays_unknown() {
    assert_eq!(logical_size(-1, 8, &FileInfo::default(), true), -1, "8 bytes cannot hold a package header and its tag");
}

#[test]
fn a_plain_stream_reports_the_bytes_that_were_written() {
    assert_eq!(logical_size(-1, 90, &FileInfo::default(), false), 90);
}

#[tokio::test]
async fn a_drive_that_is_gone_is_not_a_failure_of_the_tree_removal() {
    delete_tree(None, "bkt".into(), "photo.jpg".into(), true).await.expect("an absent drive removed nothing, which is the goal");
}

#[tokio::test]
async fn a_rename_whose_committed_metadata_vanished_on_a_quorum_of_drives_is_a_write_quorum_failure() {
    let sys = SysDirs::standard();
    let mut file_info = new_file_info("reports/report.csv", 2, 2);
    file_info.volume = "reports".into();
    file_info.data_dir = "22222222-2222-4222-8222-222222222222".into();
    file_info.size = 4;
    file_info.set_inline_data();
    let drives: Vec<Arc<drive::MetadataDrive>> = (0..4)
        .map(|_| Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound))))
        .collect();
    for disk in drives.iter().take(3) {
        disk.refuse_renames(StorageError::CommitMetaMissing);
    }
    let disks: Vec<Option<Arc<dyn StorageAPI>>> = drives.iter().map(|disk| Some(disk.clone() as Arc<dyn StorageAPI>)).collect();
    let rename = RenameMove { src: StoragePath::new(sys.tmp(), "staged/report.csv"), dst: StoragePath::new("reports", "report.csv") };

    let outcome = rename_data(&disks, &rename, &vec![file_info; 4], 3).await;
    let error = match outcome {
        Ok(_) => panic!("three of four drives lost the staged xl.meta, so the rename cannot commit"),
        Err(error) => error,
    };
    assert!(s3lite_errkit::has(&error, &ErasureError::WriteQuorum), "a vanished commit metadata is retried by the client, not answered as an absent object: {error}");
    assert_eq!(drives[3].renamed_infos().len(), 1, "the drive that took the rename is the one the rollback is asked of");
}

#[test]
fn only_a_record_with_nothing_left_to_replicate_proves_the_bytes_were_removed() {
    assert!(is_physical_removal(&FileInfo::default()), "a plain version with no replication state is a removal of the bytes");

    let mut deleted = FileInfo::default();
    deleted.deleted = true;
    assert!(!is_physical_removal(&deleted), "a delete marker is not a physical removal");

    let mut marked = FileInfo::default();
    marked.mark_deleted = true;
    assert!(!is_physical_removal(&marked), "a version still marked for deletion has its removal ahead of it");

    let mut marker_status = FileInfo::default();
    marker_status.replication_state.replication_status_internal = "COMPLETED".into();
    assert!(!is_physical_removal(&marker_status), "a marker that must be replicated is not acknowledged by an absent file");

    let mut purge_status = FileInfo::default();
    purge_status.replication_state.version_purge_status_internal = "PENDING".into();
    assert!(!is_physical_removal(&purge_status), "a pending purge of the replicas is not done yet");

    let mut replica = FileInfo::default();
    replica.replication_state.replica_status = replication::StatusType("REPLICA".into());
    assert!(!is_physical_removal(&replica), "a trusted replica delete is answered by its replica state, not by absence");
}
