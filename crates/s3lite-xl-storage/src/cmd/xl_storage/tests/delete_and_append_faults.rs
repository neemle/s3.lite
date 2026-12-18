use super::*;

// ---------------------------------------------------------------------------------------------
// What a drive answers when its own directory, its format.json or the server that owns it fails:
// the DiskInfo cache it keeps, the trash cleaner it spawns, and the probes it makes while opening.
// ---------------------------------------------------------------------------------------------

#[test]
fn a_replaced_delete_marker_names_no_data_directory_and_leaves_the_object_alone() {
    let settings = unopened_drive().host.xl_meta_settings();
    let mut xl = XlMetaV2::with_settings(settings);
    let mut marker = inline_upload("photos", "obj", VERSION_A, b"");
    marker.data = None;
    marker.deleted = true;
    xl.add_version(marker).unwrap();
    xl.add_version(inline_upload("photos", "obj", VERSION_B, b"second")).unwrap();
    let record = crate::cmd::xl_storage::error_glob::marshal_xl_meta(&xl);

    // The version being replaced is a delete marker: it carries no data directory at all, so the drive
    // neither purges anything nor reports an old directory for the caller to trash.
    let mut response = RenameDataResp::default();
    let replacing = inline_upload("photos", "obj", VERSION_A, b"third");
    let (renamed, versions) = add_renamed_version(settings, &record, &replacing, false, &mut response).unwrap();
    assert!(response.old_data_dir.is_empty(), "a delete marker owns no data directory to hand back");
    assert_eq!(versions, 2, "the version that arrives takes the place of the marker");
    let journal = metadata_format(settings).decode(&renamed).unwrap();
    let kept = journal.inline.iter().find(|item| item.key == VERSION_B.as_bytes());
    assert_eq!(kept.map(|item| item.shard.as_slice()), Some(b"second".as_slice()), "the payload of the version that stays is untouched");
}

#[test]
fn the_disk_info_cache_of_a_drive_that_was_dropped_says_the_drive_is_gone() {
    let (storage, _dir) = open_drive("cache-dropped", FORMAT);

    // The mover of a drive keeps only the cache, not the drive: it can still ask for the DiskInfo after
    // the last drive of the server has been let go.
    let cache = storage.disk_info_cache.clone();
    drop(storage);

    let error = err_of(cache.get_with_ctx());
    assert_eq!(error.to_string(), "xlStorage dropped", "the cache refuses to invent a DiskInfo for a drive that is gone");
}

#[test]
fn the_disk_info_of_a_drive_whose_directory_is_gone_reports_the_missing_disk() {
    let (storage, dir) = open_drive("drive-gone", FORMAT);

    // The drive was opened happily; later the cache refreshes its DiskInfo and the directory is no longer there.
    std::fs::remove_dir_all(dir.path()).unwrap();
    let error = err_of(format_xl::refresh_disk_info(&storage));
    assert!(is(&error, StorageError::DiskNotFound), "a drive whose directory vanished is a missing disk: {error:#}");
}

#[tokio::test]
async fn a_drive_whose_format_json_the_server_cannot_migrate_is_refused() {
    let dir = UnitDir::new("migrate-fault");
    std::fs::create_dir_all(dir.child(".s3lite.sys")).unwrap();
    std::fs::write(dir.child(".s3lite.sys/format.json"), FORMAT).unwrap();
    let mut endpoint = new_endpoint(&dir.path()).unwrap();
    (endpoint.pool_idx, endpoint.set_idx, endpoint.disk_idx) = (0, 0, 0);

    // The server was allowed to read the file but refused the migration: the drive is not treated as
    // unformatted, it is refused with the answer of the migration.
    let host = FaultyMigrateHost { bus: s3lite_kernel::domain::kernel::pubsub::new(8), os: OsMetrics::default(), code: libc::EACCES };
    let error = err_of(new_xl_storage(endpoint, false, Arc::new(host), SysDirs::new(".s3lite.sys").unwrap()));
    assert!(is(&error, StorageError::DiskAccessDenied), "a refused format.json is a refused drive: {error:#}");
    assert!(std::fs::metadata(dir.child(".s3lite.sys/config")).is_err(), "nothing was created on a drive that was refused");
}

#[tokio::test]
async fn a_drive_whose_format_json_puts_it_in_another_set_of_the_pool_is_refused() {
    // format.json puts disk-a in the second set of the layout; the endpoint says this drive is in the first one.
    let misplaced = FORMAT.replace(r#""sets":[["disk-a"]]"#, r#""sets":[["other"],["disk-a"]]"#);
    let (opened, _dir) = try_open_drive("wrong-set", Some(&misplaced), ConfigHost::new(), ".s3lite.sys");

    let error = err_of(opened);
    assert!(is(&error, StorageError::InconsistentDisk), "the set of the layout and the set of the endpoint must agree: {error:#}");
}

#[tokio::test]
async fn a_drive_whose_trash_volume_name_is_taken_by_a_file_is_refused() {
    let dir = UnitDir::new("trash-is-file");
    std::fs::create_dir_all(dir.child(".s3lite.sys")).unwrap();
    std::fs::write(dir.child(".s3lite.sys/format.json"), FORMAT).unwrap();
    std::fs::write(dir.child(".s3lite.sys/tmp"), b"not a directory").unwrap();
    let mut endpoint = new_endpoint(&dir.path()).unwrap();
    (endpoint.pool_idx, endpoint.set_idx, endpoint.disk_idx) = (0, 0, 0);

    // The drive cannot make the volumes it needs below its system directory, so it is never opened.
    let error = err_of(new_xl_storage(endpoint, false, Arc::new(ConfigHost::new()), SysDirs::new(".s3lite.sys").unwrap()));
    assert_eq!(carried_errno(&error), Some(libc::ENOTDIR), "the file standing where the trash directory belongs answers with the file system: {error:#}");
}

#[tokio::test]
async fn the_trash_cleaner_a_drive_starts_when_it_opens_ends_with_the_context_of_the_drive() {
    let dir = UnitDir::new("purge-shutdown");
    std::fs::create_dir_all(dir.child(".s3lite.sys")).unwrap();
    std::fs::write(dir.child(".s3lite.sys/format.json"), FORMAT).unwrap();
    let mut endpoint = new_endpoint(&dir.path()).unwrap();
    (endpoint.pool_idx, endpoint.set_idx, endpoint.disk_idx) = (0, 0, 0);

    // clean_up is what makes new_xl_storage spawn the cleaner of the immediate-purge queue.
    let storage = new_xl_storage(endpoint, true, Arc::new(ConfigHost::new()), SysDirs::new(".s3lite.sys").unwrap()).unwrap();
    assert!(!storage.immediate_purge.is_closed(), "the cleaner has taken the queue and keeps it open");

    // The server shuts the drive down: the cleaner sees the cancellation and returns, which closes the queue.
    storage.immediate_purge_cancel.cancel();
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while !storage.immediate_purge.is_closed() {
            tokio::task::yield_now().await;
        }
    }).await.expect("the trash cleaner of the drive did not end with its context");
}

#[tokio::test]
async fn a_drive_whose_path_leaves_no_room_for_the_file_of_its_direct_io_probe_is_refused() {
    // The drive directory itself still fits into the path limit of the file system, but the temporary file
    // the O_DIRECT probe writes below its trash volume does not.
    let base = UnitDir::new("long-drive-path");
    let mut drive = base.path();
    while drive.len() + 254 <= 4060 {
        drive.push('/');
        drive.push_str(&"d".repeat(253));
    }
    let tail = 4060 - drive.len() - 1;
    drive.push('/');
    drive.push_str(&"e".repeat(tail));
    std::fs::create_dir_all(&drive).unwrap();
    std::fs::create_dir_all(format!("{drive}/.s3lite.sys")).unwrap();
    std::fs::write(format!("{drive}/.s3lite.sys/format.json"), FORMAT).unwrap();
    assert_eq!(drive.len(), 4060, "the drive path itself is inside the limit of the file system");

    let mut endpoint = new_endpoint(&drive).unwrap();
    (endpoint.pool_idx, endpoint.set_idx, endpoint.disk_idx) = (0, 0, 0);
    let error = err_of(new_xl_storage(endpoint, false, Arc::new(ConfigHost::new()), SysDirs::new(".s3lite.sys").unwrap()));
    assert_eq!(carried_errno(&error), Some(libc::ENAMETOOLONG), "the probe file of the drive does not fit under its path: {error:#}");
    assert!(std::fs::metadata(format!("{drive}/.s3lite.sys/tmp/.trash")).is_ok_and(|meta| meta.is_dir()), "the volumes of the drive were made before the probe failed");
}

// ---------------------------------------------------------------------------------------------
// The listing, the metadata read and the trash of a version delete when the file system itself
// refuses the path of the object.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn a_listing_of_a_path_the_file_system_cannot_open_answers_what_the_file_system_said() {
    let (storage, dir) = open_drive("list-dir-loop", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();

    // A link that points at itself: the file system refuses to open it for reading. That is neither a
    // missing directory nor a missing volume, so the drive does not go looking for the access error of
    // the volume behind it and answers with the error it was given.
    std::os::unix::fs::symlink("loop", dir.child("photos/loop")).unwrap();
    let error = storage.list_dir(&ctx, "", &StoragePath::new("photos", "loop"), -1).await.unwrap_err();
    assert_eq!(carried_errno(&error), Some(libc::ELOOP), "the listing keeps the answer of the file system: {error:#}");
    assert!(!is(&error, StorageError::FileNotFound), "a link that loops back on itself is not a missing directory: {error:#}");
    assert!(!is(&error, StorageError::VolumeAccessDenied), "the volume of the listing is there and readable: {error:#}");
}

#[tokio::test]
async fn a_version_delete_on_a_drive_of_the_old_layout_names_the_object_that_holds_neither_metadata_file() {
    let (storage, dir) = open_drive("delete-legacy-both-absent", LEGACY_FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    let volume_dir = storage.get_vol_dir("photos").unwrap();

    // An object directory of a legacy drive that holds no metadata at all: the drive reads xl.meta, is
    // told it is missing, then looks for the xl.json of the old layout and reports that second read.
    std::fs::create_dir_all(dir.child("photos/old")).unwrap();
    let error = storage.read_meta_for_delete_versions(&ctx, "photos", &volume_dir, "old").unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "a legacy object with neither metadata file is a missing object: {error:#}");

    // The same delete for an object that does hold its old metadata takes the whole object directory:
    // that file is the only metadata of the object, and it held its last version.
    std::fs::create_dir_all(dir.child("photos/kept")).unwrap();
    std::fs::write(dir.child("photos/kept/xl.json"), LEGACY_JSON_XL_META).unwrap();
    storage.delete_file_versions(&ctx, "photos", "kept", &[new_file_info("kept", 4, 2)]).await.unwrap();
    assert!(!holds(&dir, "photos/kept"), "the object directory of the old metadata is removed with the metadata");
}

#[tokio::test]
async fn the_data_directory_of_a_removed_version_that_has_nowhere_in_the_trash_to_go_stops_the_delete() {
    let (storage, dir) = open_drive("delete-trash-blocked", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();

    // An object with one version whose payload lives in a data directory of its own.
    let version = staged_upload("photos", "obj", VERSION_A, DATA_A);
    storage.write_metadata(&ctx, MetaTarget { origvolume: "", volume: "photos", path: "obj" }, version.clone()).await.unwrap();
    std::fs::create_dir_all(dir.child(format!("photos/obj/{DATA_A}").as_str())).unwrap();

    // The temporary volume of the drive holds a plain file where the trash of the drive belongs, so the
    // data directory has nowhere to be moved to. A path the drive cannot reach is refused access, not
    // reported as missing, and the delete of the version stops there.
    std::fs::remove_dir_all(dir.child(".s3lite.sys/tmp")).unwrap();
    std::fs::write(dir.child(".s3lite.sys/tmp"), b"not a directory").unwrap();

    let error = storage.delete_file_versions(&ctx, "photos", "obj", &[version]).await.unwrap_err();
    assert!(is(&error, StorageError::FileAccessDenied), "the trash directory of the drive cannot be made: {error:#}");
    assert!(std::path::Path::new(&dir.child(format!("photos/obj/{DATA_A}").as_str())).is_dir(), "the payload of the version is left where it is");
    assert!(std::path::Path::new(&dir.child("photos/obj/xl.meta")).is_file(), "the metadata is not rewritten when the data directory of the removed version could not be moved");
}

#[tokio::test]
async fn the_delete_of_an_object_whose_only_version_is_a_delete_marker_trashes_no_data_directory() {
    let (storage, dir) = open_drive("delete-marker-alone", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();

    // A delete marker: a version with no payload and no data directory of its own, so the delete of it
    // has nothing to move to the trash once the version is out of the metadata.
    let mut marker = inline_upload("photos", "obj", VERSION_B, b"");
    marker.data = None;
    marker.deleted = true;
    marker.size = 0;
    marker.parts = Vec::new();
    storage.write_metadata(&ctx, MetaTarget { origvolume: "", volume: "photos", path: "obj" }, marker.clone()).await.unwrap();
    assert!(std::path::Path::new(&dir.child("photos/obj/xl.meta")).is_file(), "the marker is the whole metadata of the object");

    storage.delete_file_versions(&ctx, "photos", "obj", &[marker]).await.unwrap();
    assert!(!holds(&dir, "photos/obj"), "the metadata of an object whose last version was a delete marker goes away with it");
}

#[tokio::test]
async fn a_version_delete_that_asks_for_a_version_id_the_drive_cannot_read_is_answered_for_a_delete() {
    let (storage, dir) = open_drive("delete-version-id-unreadable", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    storage.write_metadata(&ctx, MetaTarget { origvolume: "", volume: "photos", path: "obj" }, inline_upload("photos", "obj", VERSION_A, b"hello")).await.unwrap();

    // The caller names a version id the drive cannot read and says the version it removes is a delete.
    // A version that is not there is ignored only for a plain delete; for a delete the drive answers
    // with what it found instead of quietly doing nothing.
    let mut asked = new_file_info("obj", 4, 2);
    asked.volume = "photos".to_string();
    asked.version_id = "not-a-version-id".to_string();
    asked.deleted = true;
    asked.mod_time = s3lite_time::Timestamp::from_secs_nanos(1_700_000_000, 0);
    let error = storage.delete_file_versions(&ctx, "photos", "obj", &[asked]).await.unwrap_err();
    assert!(is(&error, StorageError::FileVersionNotFound), "the version id of a delete is read whatever the object holds: {error:#}");
    assert!(std::path::Path::new(&dir.child("photos/obj/xl.meta")).is_file(), "nothing of the object is touched for a version id the drive cannot read");
}

#[tokio::test]
async fn the_cleaner_of_an_immediate_purge_ends_when_the_drive_that_spawned_it_is_gone() {
    let mut drive = unopened_drive();
    let ctx = Ctx::background();

    // The drive no longer holds a sending end of its immediate purge queue, which is what a dropped
    // drive leaves while the cleaner it spawned still holds the receiving end: the cleaner finds that
    // no directory can ever arrive on the queue and ends instead of waiting for one.
    let (unused_tx, _unused_rx) = tokio::sync::mpsc::channel::<String>(1);
    let last_sender = std::mem::replace(&mut drive.immediate_purge, unused_tx);
    drop(last_sender);

    tokio::time::timeout(std::time::Duration::from_secs(10), drive.cleanup_trash_immediate_callers(&ctx)).await.unwrap();
}

// ---------------------------------------------------------------------------------------------
// A write the device refuses, and the format file of a drive that is no longer the file it was
// opened on.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn a_write_to_a_target_that_answers_that_it_holds_no_more_space_stops_at_the_write() {
    let (storage, dir) = open_drive("write-full-device", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();

    // /dev/full answers every write with ENOSPC, exactly as a volume that has run out of space does.
    // The drive opens the target, hands it the payload, and the write is what fails; the drive then
    // shortens the file to say that it wrote only partly and returns what the device answered.
    std::os::unix::fs::symlink("/dev/full", dir.child("photos/full")).unwrap();
    let error = storage.write_all(&ctx, "photos", "full", vec![7u8; 10]).await.unwrap_err();
    assert_eq!(carried_errno(&error), Some(libc::ENOSPC), "the payload never reached the device: {error:#}");
    assert_eq!(std::fs::read_link(dir.child("photos/full")).unwrap(), std::path::Path::new("/dev/full"), "the target of the failed write is left as it was");
}

#[tokio::test]
async fn the_append_of_a_payload_to_a_target_that_answers_that_it_holds_no_more_space_stops_at_the_write() {
    let (storage, dir) = open_drive("append-full-device", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();

    // The same device under the append that the healing of old-format objects uses: the file opens,
    // the bytes are handed to it, and the device refuses them.
    std::os::unix::fs::symlink("/dev/full", dir.child("photos/full")).unwrap();
    let error = storage.append_file(&ctx, "photos", "full", vec![9u8; 8]).await.unwrap_err();
    assert_eq!(carried_errno(&error), Some(libc::ENOSPC), "the appended payload never reached the device: {error:#}");
    assert_eq!(std::fs::read_link(dir.child("photos/full")).unwrap(), std::path::Path::new("/dev/full"), "the append left the target alone");
}
