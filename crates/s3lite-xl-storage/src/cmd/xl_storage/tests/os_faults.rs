//! What the drive answers when the operating system fails a call that worked a moment before: the stat of a file it
//! has just opened, the descriptor table that is full, the data sync of a written file, the stat of the drive itself,
//! a full directory at a rename. The host of the drive makes the OS answer the error (`XlStorageHost::os_fault`),
//! and only on the path the test names, so everything else the drive does is the real file system.
use super::*;
use crate::cmd::xl_storage::err_error::get_disk_info;
use crate::cmd::xl_storage::SyncFileSource;
use crate::host::OsCall;
use crate::host_faults_tests::{FaultPlan, FaultyHost};
use s3lite_ports::ports::storage::FileSlice;

/// An open drive with the volume `photos`, and the plan of failures its host answers (empty).
async fn faulty_drive(tag: &str) -> (Arc<XlStorage>, UnitDir, FaultPlan) {
    let host = ConfigHost::new();
    let plan = host.plan.clone();
    let (opened, dir) = try_open_drive(tag, Some(FORMAT), host, ".s3lite.sys");
    let storage = opened.unwrap();
    storage.make_vol(&Ctx::background(), "photos").await.unwrap();
    (storage, dir, plan)
}

/// How many entries the trash directory of the drive holds (the probe file of the drive's open stays in it).
fn trash_entries(dir: &UnitDir) -> usize {
    std::fs::read_dir(dir.child(".s3lite.sys/tmp/.trash")).unwrap().count()
}

fn assert_errno(error: &Error, errno: i32, what: &str) {
    assert_eq!(carried_errno(error), Some(errno), "{what}: {error:#}");
}

#[tokio::test]
async fn the_metadata_of_an_object_whose_file_cannot_be_stat_ed_after_it_was_opened_is_not_read() {
    let (storage, dir, plan) = faulty_drive("fstat-meta").await;
    let ctx = Ctx::background();
    storage.write_metadata(&ctx, MetaTarget { origvolume: "", volume: "photos", path: "obj" }, inline_upload("photos", "obj", VERSION_A, b"hello")).await.unwrap();
    let meta = dir.child("photos/obj/xl.meta");
    plan.fail(OsCall::Fstat, "photos/obj/xl.meta", libc::EIO);

    let error = storage.read_metadata(&ctx, &meta).await.unwrap_err();

    assert_errno(&error, libc::EIO, "the failing stat of the file is the answer of the read");
    plan.heal();
    assert!(!storage.read_metadata(&ctx, &meta).await.unwrap().is_empty(), "the same file reads once the disk answers again");
}

#[tokio::test]
async fn a_file_whose_size_cannot_be_told_after_it_was_opened_is_not_read_whole() {
    let (storage, dir, plan) = faulty_drive("fstat-read-all").await;
    let ctx = Ctx::background();
    std::fs::write(dir.child("photos/note.txt"), b"hello").unwrap();
    plan.fail(OsCall::Fstat, "photos/note.txt", libc::EIO);

    let error = storage.read_all(&ctx, "photos", "note.txt").await.unwrap_err();

    assert_errno(&error, libc::EIO, "the failing stat of the file is the answer of the read");
    plan.heal();
    assert_eq!(storage.read_all(&ctx, "photos", "note.txt").await.unwrap(), b"hello", "the same file reads once the disk answers again");
}

#[tokio::test]
async fn a_file_whose_state_cannot_be_told_after_it_was_opened_is_not_read_at_an_offset() {
    let (storage, dir, plan) = faulty_drive("fstat-read-file").await;
    let ctx = Ctx::background();
    std::fs::write(dir.child("photos/note.txt"), b"hello").unwrap();
    plan.fail(OsCall::Fstat, "photos/note.txt", libc::EIO);
    let mut buffer = [0u8; 5];

    let error = storage.read_file(&ctx, &StoragePath::new("photos", "note.txt"), FileSlice { offset: 0, buf: &mut buffer }, None).await.unwrap_err();

    assert_errno(&error, libc::EIO, "the failing stat of the file is the answer of the read");
    assert_eq!(buffer, [0u8; 5], "nothing was read into the buffer");
}

#[tokio::test]
async fn a_file_whose_state_cannot_be_told_after_it_was_opened_is_not_streamed_as_a_range() {
    let (storage, dir, plan) = faulty_drive("fstat-stream").await;
    let ctx = Ctx::background();
    std::fs::write(dir.child("photos/note.txt"), b"hello").unwrap();
    plan.fail(OsCall::Fstat, "photos/note.txt", libc::EIO);

    let error = storage.read_file_stream(&ctx, "photos", "note.txt", ByteRange { offset: 1, length: 3 }).await.err().expect("the range was served");

    assert_errno(&error, libc::EIO, "the failing stat of the file is the answer of the stream");
}

#[tokio::test]
async fn a_part_whose_size_cannot_be_told_after_it_was_opened_cannot_be_verified() {
    let (storage, dir, plan) = faulty_drive("fstat-bitrot").await;
    let ctx = Ctx::background();
    std::fs::create_dir_all(dir.child("photos/obj/data")).unwrap();
    std::fs::write(dir.child("photos/obj/data/part.1"), b"abcdefghij").unwrap();
    let mut hasher = s3lite_types::reloc::erasure::SHA256.new();
    hasher.write_from(b"abcdefghij").unwrap();
    let sum = hasher.sum(&[]);
    plan.fail(OsCall::Fstat, "photos/obj/data/part.1", libc::EIO);

    let error = storage.bitrot_verify(&ctx, &dir.child("photos/obj/data/part.1"), BitrotSpec { part_size: 10, algo: s3lite_types::reloc::erasure::SHA256, sum: &sum, shard_size: 0 }).await.unwrap_err();

    assert_errno(&error, libc::EIO, "the failing stat of the part is the answer of the verification");
}

#[tokio::test]
async fn a_file_that_cannot_get_a_second_descriptor_is_not_written() {
    let (storage, dir, plan) = faulty_drive("dup-create").await;
    let ctx = Ctx::background();
    plan.fail(OsCall::Dup, "photos/part.bin", libc::EMFILE);

    let error = storage.create_file(&ctx, "", &StoragePath::new("photos", "part.bin"), SyncFileSource { size: 5, reader: &mut &b"hello"[..] }).await.unwrap_err();

    assert_errno(&error, libc::EMFILE, "the full descriptor table is the answer of the create");
    assert!(std::fs::read(dir.child("photos/part.bin")).map_or(true, |written| written.is_empty()), "no byte of the part was written");
}

#[tokio::test]
async fn a_written_file_whose_data_cannot_be_synced_is_not_a_created_file() {
    let (storage, _dir, plan) = faulty_drive("fdatasync-create").await;
    let ctx = Ctx::background();
    plan.fail(OsCall::Fdatasync, "photos/part.bin", libc::EIO);

    let error = storage.create_file(&ctx, "", &StoragePath::new("photos", "part.bin"), SyncFileSource { size: 5, reader: &mut &b"hello"[..] }).await.unwrap_err();

    assert_errno(&error, libc::EIO, "the failing data sync is the answer of the create");
}

#[tokio::test]
async fn a_drive_whose_directory_cannot_be_stat_ed_when_its_info_is_refreshed_is_a_failing_disk() {
    let (storage, _dir, plan) = faulty_drive("statfs-refresh").await;
    plan.fail(OsCall::Statfs, &storage.drive_path, libc::EIO);

    let error = err_of(format_xl::refresh_disk_info(&storage));

    assert!(is(&error, StorageError::FaultyDisk), "the EIO of the stat of the drive is a faulty disk: {error:#}");
    plan.heal();
    assert!(format_xl::refresh_disk_info(&storage).is_ok(), "the info of the same drive is read once the disk answers again");
}

#[tokio::test]
async fn a_drive_whose_directory_cannot_be_stat_ed_when_it_is_opened_is_not_opened() {
    let host = ConfigHost::new();
    host.plan.fail(OsCall::Statfs, "statfs-open", libc::EIO);

    let (opened, _dir) = try_open_drive("statfs-open", Some(FORMAT), host, ".s3lite.sys");

    let error = err_of(opened);
    assert!(is(&error, StorageError::FaultyDisk), "the EIO of the stat of the drive is a faulty disk: {error:#}");
}

#[test]
fn a_drive_whose_device_cannot_be_compared_with_the_root_device_is_a_failing_disk() {
    let dir = UnitDir::new("root-disk-stat");
    let plan = FaultPlan::new();
    plan.fail(OsCall::RootDiskStat, &dir.path(), libc::EIO);

    let error = err_of(get_disk_info(&FaultyHost::checking_root_disk(&plan), &dir.path()));

    assert!(is(&error, StorageError::FaultyDisk), "the EIO of the stat that compares the devices is a faulty disk: {error:#}");
}

#[tokio::test]
async fn a_probe_of_direct_io_whose_write_is_refused_as_invalid_says_the_disk_does_not_support_it() {
    let (storage, _dir, plan) = faulty_drive("direct-probe").await;
    // The file system lets the probe file be opened with O_DIRECT and then refuses the aligned write.
    plan.fail(OsCall::DirectProbeWrite, ".writable-check-", libc::EINVAL);
    let error = err_of(storage.check_o_direct_disk_support("EXT4"));
    assert!(is(&error, StorageError::UnsupportedDisk), "{error:#}");

    // Any other failure of that write is told as it is.
    plan.heal();
    plan.fail(OsCall::DirectProbeWrite, ".writable-check-", libc::EIO);
    let error = err_of(storage.check_o_direct_disk_support("EXT4"));
    assert_errno(&error, libc::EIO, "a failing disk is not an unsupported one");

    plan.heal();
    storage.check_o_direct_disk_support("EXT4").unwrap();
}

#[tokio::test]
async fn a_file_that_cannot_be_renamed_into_the_trash_of_a_full_drive_is_removed_instead() {
    let (storage, dir, plan) = faulty_drive("trash-full-file").await;
    std::fs::write(dir.child("photos/plain"), b"x").unwrap();
    let trash_before = trash_entries(&dir);
    plan.fail(OsCall::Rename, "photos/plain", libc::ENOSPC);

    storage.move_to_trash(&dir.child("photos/plain"), false, false).await.unwrap();

    assert!(!holds(&dir, "photos/plain"), "the file is gone");
    assert_eq!(trash_entries(&dir), trash_before, "and nothing was moved to the trash");
}

#[tokio::test]
async fn a_directory_tree_that_cannot_be_renamed_into_the_trash_of_a_full_drive_is_removed_instead() {
    let (storage, dir, plan) = faulty_drive("trash-full-tree").await;
    std::fs::create_dir_all(dir.child("photos/tree/inner")).unwrap();
    std::fs::write(dir.child("photos/tree/inner/leaf"), b"x").unwrap();
    let trash_before = trash_entries(&dir);
    plan.fail(OsCall::Rename, "photos/tree", libc::ENOSPC);

    storage.move_to_trash(&dir.child("photos/tree"), true, false).await.unwrap();

    assert!(!holds(&dir, "photos/tree"), "the tree is gone");
    assert_eq!(trash_entries(&dir), trash_before, "and nothing was moved to the trash");
}

#[tokio::test]
async fn a_directory_tree_whose_trash_directory_cannot_be_made_on_a_full_drive_is_removed_instead() {
    let (storage, dir, plan) = faulty_drive("trash-no-directory").await;
    std::fs::create_dir_all(dir.child("photos/tree")).unwrap();
    std::fs::write(dir.child("photos/tree/leaf"), b"x").unwrap();
    plan.fail(OsCall::Mkdir, ".trash", libc::ENOSPC);

    storage.move_to_trash(&dir.child("photos/tree"), true, false).await.unwrap();

    assert!(!holds(&dir, "photos/tree"), "the tree is gone although the trash could not take it");
}

#[tokio::test]
async fn an_empty_directory_object_that_became_a_file_before_it_was_removed_is_a_refused_destination() {
    let (storage, dir, plan) = faulty_drive("rmdir-notdir").await;
    std::fs::create_dir_all(dir.child("photos/object")).unwrap();
    // Another writer replaced the directory by a file between the stat that saw a directory and the removal.
    plan.fail(OsCall::Remove, "photos/object", libc::ENOTDIR);

    let error = err_of(storage.clear_empty_dir_destination(&dir.child("photos/object")));

    assert!(is(&error, StorageError::FileAccessDenied), "{error:#}");
    assert!(holds(&dir, "photos/object"), "nothing was removed");
}
