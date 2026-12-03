//! The wrapper the server puts around its own drive: every call checks the disk ID, is counted and timed, and runs
//! under the deadline of the drive before the drive itself is asked. The drive below the wrapper is a real formatted
//! drive in a temporary directory; only the two engine hooks of the host (the directory walker and the namespace
//! scanner, which belong to the running server) answer as doubles.
use super::super::*;
use super::*;
use crate::prelude::{Error, Result};
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::cmd::storage_interface::StorageAPI;
use s3lite_ports::ports::storage::{DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StoragePath, VersionLoc};
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_types::cmd::{new_file_info, DiskInfoOptions, FileInfo, ObjectPartInfo};
use s3lite_types::cmd::{CHECK_PART_FILE_NOT_FOUND, CHECK_PART_SUCCESS, DeleteOptions, RenameOptions, UpdateMetadataOpts};
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::time::Duration;

const DISK_ID: &str = "disk-a";

/// A version id is encoded as bytes in xl.meta, so it has to be a UUID.
const V1: &str = "11111111-1111-4111-8111-111111111111";
const V2: &str = "22222222-2222-4222-8222-222222222222";
const DATA_DIR: &str = "33333333-3333-4333-8333-333333333333";
const OTHER_DIR: &str = "44444444-4444-4444-8444-444444444444";
const FORMAT: &str = concat!(
    r#"{"version":"1","format":"xl","id":"d","#,
    r#""xl":{"version":"3","this":"disk-a","sets":[["disk-a"]],"distributionAlgo":"SIPMOD+PARITY"}}"#
);

fn is(err: &Error, want: StorageError) -> bool {
    s3lite_errkit::has(err, &want)
}

/// What the doubles of the engine hooks did, so that a test can see what the wrapper handed them.
#[derive(Default)]
struct Hooks {
    walked: AtomicI32,
    scanner_slept: AtomicBool,
}

struct ApiHost {
    bus: crate::host::TraceBus,
    os: OsMetrics,
    hooks: Hooks,
}

#[async_trait::async_trait]
impl XlStorageHost for ApiHost {
    fn is_cicd(&self) -> bool {
        true
    }
    fn drive_max_timeout(&self) -> Duration {
        Duration::from_secs(30)
    }
    fn trace(&self) -> crate::host::TraceBus {
        self.bus.clone()
    }
    fn os_metrics(&self) -> &OsMetrics {
        &self.os
    }
    async fn walk_dir(&self, _disk: &XlStorage, _ctx: &Ctx, options: WalkDirOptions, mut wr: crate::host::WalkDirWriter) -> Result<()> {
        use tokio::io::AsyncWriteExt;
        self.hooks.walked.fetch_add(1, Ordering::SeqCst);
        wr.write_all(format!("{}|{}\n", options.bucket, options.base_dir).as_bytes()).await?;
        wr.flush().await?; Ok(())
    }
    async fn ns_scanner(&self, _disk: &Arc<XlStorage>, _ctx: &Ctx, request: crate::host::NsScanRequest) -> Result<s3lite_types::reloc::usage_cache::DataUsageCache> {
        crate::support::close_updates(request.updates);
        self.hooks.scanner_slept.store((request.we_sleep)(), Ordering::SeqCst);
        let mut cache = request.cache;
        cache.info.name = format!("{}:{}", cache.info.name, request.scan_mode);
        Ok(cache)
    }
}

struct Drive {
    directory: std::path::PathBuf,
    disk: Arc<XlStorageDiskIDCheck>,
}

impl Drop for Drive {
    fn drop(&mut self) {
        self.disk.disk_ctx.cancel();
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

/// A drive in a temporary directory. `formatted` writes `format.json` before the drive is opened, which is what makes
/// it a member of a set with an ID the wrapper can remember.
fn drive(tag: &str, formatted: bool) -> Drive {
    let directory = std::env::temp_dir().join(format!("s3lite-xl-api-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    if formatted {
        std::fs::create_dir_all(directory.join(".minio.sys")).unwrap();
        std::fs::write(directory.join(".minio.sys/format.json"), FORMAT).unwrap();
    }
    let host = Arc::new(ApiHost {
        bus: s3lite_kernel::domain::kernel::pubsub::new(8),
        os: OsMetrics::default(),
        hooks: Hooks::default(),
    });
    let mut endpoint = new_endpoint(directory.to_str().unwrap()).unwrap();
    (endpoint.pool_idx, endpoint.set_idx, endpoint.disk_idx) = (0, 0, 0);
    let storage = new_xl_storage(endpoint, false, host, SysDirs::new(".minio.sys").unwrap()).unwrap();
    Drive { directory, disk: new_xl_storage_disk_id_check(storage, false) }
}

/// A version of an object stored inline: no data directory, so its whole content lives in `xl.meta`.
fn inline_version(volume: &str, name: &str, version_id: &str, payload: &[u8]) -> FileInfo {
    let mut info = new_file_info(name, 4, 2);
    info.volume = volume.to_string();
    info.name = name.to_string();
    info.version_id = version_id.to_string();
    info.size = payload.len() as i64;
    info.mod_time = Timestamp::from_secs_nanos(1_700_000_000, 0);
    info.data = Some(payload.to_vec());
    info.parts = vec![ObjectPartInfo {
        number: 1,
        size: payload.len() as i64,
        actual_size: payload.len() as i64,
        mod_time: info.mod_time,
        ..Default::default()
    }];
    info
}

#[tokio::test]
async fn a_formatted_drive_answers_for_itself_and_for_its_place_in_the_layout() {
    let drive = drive("identity", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);

    assert_eq!(disk.string(), drive.directory.to_str().unwrap(), "the drive is named by its directory");
    assert!(disk.is_local(), "a drive of this node");
    assert_eq!(disk.hostname(), "", "a path endpoint names no host");
    assert_eq!(disk.endpoint().url.path, drive.directory.to_str().unwrap());
    assert_eq!(disk.get_disk_loc(), (0, 0, 0), "the endpoint says where the drive sits");
    assert_eq!(disk.get_disk_id().unwrap(), DISK_ID);
    assert!(disk.is_online(), "the remembered ID is the one format.json holds");
    assert_eq!(disk.last_conn(), Timestamp::default(), "a local drive never reconnected");
    assert!(disk.healing().is_none(), "a drive that was never replaced heals nothing");
    assert_eq!(disk.waiting_calls(), 0, "no call is on the drive right now");
    assert!(Arc::clone(&disk).as_any_arc().is_some_and(|any| any.is::<XlStorageDiskIDCheck>()));

    disk.close().unwrap();
    assert!(disk.disk_ctx.is_cancelled(), "closing the drive ends its own context");
}

#[tokio::test]
async fn a_drive_that_is_not_formatted_is_not_online_although_it_still_answers() {
    let drive = drive("unformatted", false);
    let disk = drive.disk.clone();

    let error = disk.get_disk_id().unwrap_err();
    assert!(is(&error, StorageError::UnformattedDisk), "{error:#}");
    assert!(!disk.is_online(), "without format.json the drive is not a member of a set");

    // The wrapper lets calls through while it remembers no ID: the server is still bringing the drive up.
    disk.make_vol(&Ctx::background(), "photos".to_string()).await.unwrap();
    assert_eq!(disk.stat_vol(&Ctx::background(), "photos".to_string()).await.unwrap().name, "photos");
}

#[tokio::test]
async fn a_drive_that_was_replaced_is_refused_until_it_is_named_again() {
    let drive = drive("replaced", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();

    // A call that names the disk ID it expects is refused when the drive reports another one.
    let mut sink = tokio::io::BufWriter::new(Vec::new());
    let error = disk
        .walk_dir(&ctx, WalkDirOptions { bucket: "photos".to_string(), disk_id: "some-other-disk".to_string(), ..Default::default() }, &mut sink)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("does not match"), "{error:#}");

    // A drive whose format.json no longer holds the remembered ID is gone for this wrapper.
    disk.set_disk_id("a-disk-that-is-not-here");
    assert!(!disk.is_online());
    let error = disk.make_vol(&ctx, "photos".to_string()).await.unwrap_err();
    assert!(is(&error, StorageError::DiskNotFound), "{error:#}");
    let error = disk.walk_dir(&ctx, WalkDirOptions::default(), &mut sink).await.unwrap_err();
    assert!(is(&error, StorageError::DiskNotFound), "{error:#}");

    // Naming the drive again makes it usable: nothing else has to change.
    disk.set_disk_id(DISK_ID);
    assert!(disk.is_online());
    disk.walk_dir(&ctx, WalkDirOptions { bucket: "photos".to_string(), ..Default::default() }, &mut sink).await.unwrap();
    assert_eq!(std::str::from_utf8(sink.get_ref()).unwrap(), "photos|\n");
}

#[tokio::test]
async fn a_canceled_call_is_refused_before_the_drive_is_asked() {
    let drive = drive("canceled", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let canceled = Ctx::background().child();
    canceled.cancel();

    assert!(disk.disk_info(&canceled, DiskInfoOptions::default()).await.unwrap_err().to_string().contains("canceled"));
    assert!(disk.make_vol(&canceled, "photos".to_string()).await.unwrap_err().to_string().contains("canceled"));
    assert!(disk.list_vols(&canceled).await.unwrap_err().to_string().contains("canceled"));

    // DeleteVersions answers for every version it was given, since none of them was deleted.
    let versions = vec![
        s3lite_types::cmd::FileInfoVersions { name: "one".to_string(), ..Default::default() },
        s3lite_types::cmd::FileInfoVersions { name: "two".to_string(), ..Default::default() },
    ];
    let errors = disk.delete_versions(&canceled, "photos".to_string(), versions.clone(), Default::default()).await;
    assert_eq!(errors.len(), 2, "one answer per version");
    assert!(errors.iter().all(|error| error.as_ref().is_some_and(|error| error.to_string().contains("canceled"))));

    // The scanner closes the updates channel it was handed before reporting the cancellation.
    let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
    let cache = disk
        .ns_scanner(&canceled, Default::default(), NSScannerOpts { updates: Some(sender), scan_mode: crate::admin_types::HEAL_NORMAL_SCAN, should_sleep: Box::new(|| false) })
        .await
        .unwrap_err();
    assert!(cache.to_string().contains("canceled"), "{cache:#}");
    assert!(receiver.recv().await.is_none(), "the channel of a refused scan is closed");
}

#[tokio::test]
async fn the_volumes_of_a_drive_are_made_listed_stat_and_removed() {
    let drive = drive("volumes", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();

    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    let error = disk.make_vol(&ctx, "photos".to_string()).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeExists), "{error:#}");
    let error = disk.make_vol(&ctx, "ab".to_string()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &s3lite_types::domain::types::typed_errors::RequestError::InvalidArgument), "{error:#}");

    // A bulk make tolerates the volumes that are already there.
    disk.make_vol_bulk(&ctx, vec!["photos".to_string(), "movies".to_string()]).await.unwrap();
    std::fs::write(drive.directory.join("loose-file"), b"x").unwrap();
    std::fs::create_dir(drive.directory.join("ab")).unwrap();
    let listed = disk.list_vols(&ctx).await.unwrap();
    let names: Vec<&str> = listed.iter().map(|volume| volume.name.as_str()).collect();
    assert!(names.contains(&"photos") && names.contains(&"movies"), "{names:?}");
    assert!(names.contains(&".minio.sys"), "the drive lists every directory that can name a volume, its own system directory included");
    assert!(!names.contains(&"ab"), "a name shorter than three characters is not a volume");
    assert!(!names.contains(&"loose-file"), "a file in the root of the drive is not a volume");

    assert_eq!(disk.stat_vol(&ctx, "movies".to_string()).await.unwrap().name, "movies");
    let error = disk.stat_vol(&ctx, "nowhere".to_string()).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // A volume that holds an object is not empty; forcing it takes the whole tree.
    disk.write_all(&ctx, "movies".to_string(), "one/xl.meta".to_string(), b"meta".to_vec()).await.unwrap();
    let error = disk.delete_vol(&ctx, "movies".to_string(), false).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotEmpty), "{error:#}");
    disk.delete_vol(&ctx, "movies".to_string(), true).await.unwrap();
    assert!(is(&disk.stat_vol(&ctx, "movies".to_string()).await.unwrap_err(), StorageError::VolumeNotFound));
    assert!(!drive.directory.join("movies").exists(), "the tree of a forced delete is gone");
}

#[tokio::test]
async fn an_object_written_through_the_wrapper_is_read_back_as_metadata_and_as_raw_bytes() {
    let drive = drive("metadata", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    let version = inline_version("photos", "a/b.txt", V1, b"hello");
    disk.write_metadata(&ctx, "photos".to_string(), StoragePath::new("photos", "a/b.txt"), version.clone()).await.unwrap();

    let read = disk.read_version(&ctx, VersionLoc { path: StoragePath::new("photos", "a/b.txt"), ..Default::default() }, ReadOptions::default()).await.unwrap();
    assert_eq!(read.name, "a/b.txt");
    assert_eq!(read.size, 5);
    assert_eq!(read.version_id, V1);

    let raw = disk.read_xl(&ctx, "photos".to_string(), "a/b.txt".to_string(), false).await.unwrap();
    let meta_only = raw.buf.clone().unwrap();
    let whole = disk.read_all(&ctx, "photos".to_string(), "a/b.txt/xl.meta".to_string()).await.unwrap();
    assert!(meta_only.len() < whole.len(), "a raw read without the data stops before the inline payload");
    assert_eq!(&whole[..meta_only.len()], meta_only.as_slice(), "what it stops at is the head of xl.meta");
    assert!(whole.ends_with(b"hello"), "the payload of an inline version is written at the end of xl.meta");
    let with_data = disk.read_xl(&ctx, "photos".to_string(), "a/b.txt".to_string(), true).await.unwrap().buf.unwrap();
    assert_eq!(with_data, whole, "asking for the data reads the whole file");

    // The listing of the object directory and a stat of one of its files.
    let entries = disk.list_dir(&ctx, String::new(), StoragePath::new("photos", "a/b.txt"), -1).await.unwrap();
    assert_eq!(entries, vec!["xl.meta".to_string()]);
    let stats = disk.stat_info_file(&ctx, "photos".to_string(), "a/b.txt/xl.meta".to_string(), false).await.unwrap();
    assert_eq!(stats.len(), 1);
    assert_eq!(stats[0].name, "a/b.txt/xl.meta");
    assert_eq!(stats[0].size, whole.len() as i64, "the stat names the size of the file on disk");
    assert!(!stats[0].dir);

    // A version that is not there is named as such when the caller asks for a version.
    let error = disk
        .read_version(&ctx, VersionLoc { path: StoragePath::new("photos", "a/b.txt"), version_id: V2.to_string(), ..Default::default() }, ReadOptions::default())
        .await
        .unwrap_err();
    assert!(is(&error, StorageError::FileVersionNotFound), "{error:#}");
}

#[tokio::test]
async fn a_drive_reads_and_writes_a_plain_file_of_a_bucket() {
    let drive = drive("files", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), "notes.txt".to_string(), b"abcdefgh".to_vec()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), "dir/file".to_string(), b"x".to_vec()).await.unwrap();

    // ReadFile fills a slice of the caller from an offset of the file.
    let mut head = [0u8; 4];
    assert_eq!(disk.read_file(&ctx, StoragePath::new("photos", "notes.txt"), FileSlice { offset: 0, buf: &mut head }, None).await.unwrap(), 4);
    assert_eq!(&head, b"abcd");
    let mut tail = [0u8; 4];
    assert_eq!(disk.read_file(&ctx, StoragePath::new("photos", "notes.txt"), FileSlice { offset: 4, buf: &mut tail }, None).await.unwrap(), 4);
    assert_eq!(&tail, b"efgh");

    // The three refusals of ReadFile: a negative offset, a slice that starts past the end, and a directory.
    let error = disk.read_file(&ctx, StoragePath::new("photos", "notes.txt"), FileSlice { offset: -1, buf: &mut head }, None).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a negative offset is a bad request: {error:#}");
    let error = disk.read_file(&ctx, StoragePath::new("photos", "notes.txt"), FileSlice { offset: 8, buf: &mut head }, None).await.unwrap_err();
    assert!(error.to_string().contains("end of file"), "nothing can be read past the end of the file: {error:#}");
    let error = disk.read_file(&ctx, StoragePath::new("photos", "dir"), FileSlice { offset: 0, buf: &mut head }, None).await.unwrap_err();
    assert!(is(&error, StorageError::IsNotRegular), "a directory is not a file: {error:#}");

    // AppendFile adds to a file, and creates the file and its directories when they are not there.
    disk.append_file(&ctx, "photos".to_string(), "notes.txt".to_string(), b"ij".to_vec()).await.unwrap();
    assert_eq!(disk.read_all(&ctx, "photos".to_string(), "notes.txt".to_string()).await.unwrap(), b"abcdefghij".to_vec());
    disk.append_file(&ctx, "photos".to_string(), "new/log".to_string(), b"first".to_vec()).await.unwrap();
    assert_eq!(disk.read_all(&ctx, "photos".to_string(), "new/log".to_string()).await.unwrap(), b"first".to_vec());

    // CreateFile writes exactly the announced size of a reader and never replaces a file that is already there.
    let mut body: &[u8] = b"created";
    disk.create_file(&ctx, String::new(), StoragePath::new("photos", "made.txt"), FileSource { size: 7, reader: &mut body }).await.unwrap();
    assert_eq!(disk.read_all(&ctx, "photos".to_string(), "made.txt".to_string()).await.unwrap(), b"created".to_vec());
    let mut again: &[u8] = b"created";
    assert!(disk.create_file(&ctx, String::new(), StoragePath::new("photos", "made.txt"), FileSource { size: 7, reader: &mut again }).await.is_err(), "CreateFile does not overwrite");
    let mut other: &[u8] = b"x";
    let error = disk.create_file(&ctx, "nowhere".to_string(), StoragePath::new("photos", "late.txt"), FileSource { size: 1, reader: &mut other }).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "the original volume of the request is checked first: {error:#}");

    // ReadFileStream: the whole file, one range, and the two refusals of the range.
    let mut whole = disk.read_file_stream(&ctx, StoragePath::new("photos", "notes.txt"), 0, -1).await.unwrap();
    let mut all = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut whole, &mut all).await.unwrap();
    assert_eq!(all, b"abcdefghij".to_vec(), "a negative length reads the file to its end");
    let mut ranged = disk.read_file_stream(&ctx, StoragePath::new("photos", "notes.txt"), 3, 4).await.unwrap();
    let mut piece = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut ranged, &mut piece).await.unwrap();
    assert_eq!(piece, b"defg".to_vec(), "a range starts at its offset and stops at its length");
    let error = disk.read_file_stream(&ctx, StoragePath::new("photos", "notes.txt"), -1, 4).await.err().unwrap();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "{error:#}");
    let error = disk.read_file_stream(&ctx, StoragePath::new("photos", "notes.txt"), 6, 100).await.err().unwrap();
    assert!(is(&error, StorageError::FileCorrupt), "a range the file cannot satisfy: {error:#}");
}

#[tokio::test]
async fn a_drive_checks_the_parts_of_an_object_and_reads_their_metadata() {
    let drive = drive("parts", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    let version = inline_version("photos", "obj", V1, b"hello");
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "obj"), version.clone()).await.unwrap();

    // CheckParts looks for <object>/<data dir>/part.N: a data directory that is not there answers for every part.
    let mut on_disk = version.clone();
    on_disk.data = None;
    on_disk.data_dir = DATA_DIR.to_string();
    let checked = disk.check_parts(&ctx, "photos".to_string(), "obj".to_string(), on_disk.clone()).await.unwrap();
    assert_eq!(checked.results, vec![CHECK_PART_FILE_NOT_FOUND]);

    // The part is found once its file exists and is not shorter than the shard the metadata announces.
    disk.write_all(&ctx, "photos".to_string(), format!("obj/{DATA_DIR}/part.1"), vec![b'x'; 4096]).await.unwrap();
    let checked = disk.check_parts(&ctx, "photos".to_string(), "obj".to_string(), on_disk.clone()).await.unwrap();
    assert_eq!(checked.results, vec![CHECK_PART_SUCCESS]);

    // A part size below zero cannot be satisfied by any file: the whole answer is refused.
    let mut negative = on_disk.clone();
    negative.parts[0].size = -1;
    let error = disk.check_parts(&ctx, "photos".to_string(), "obj".to_string(), negative.clone()).await.unwrap_err();
    assert!(is(&error, StorageError::FileCorrupt), "{error:#}");
    let error = disk.verify_file(&ctx, "photos".to_string(), "obj".to_string(), negative).await.unwrap_err();
    assert!(is(&error, StorageError::FileCorrupt), "{error:#}");

    // VerifyFile reads every part and checks it: a part that is not there is reported, it is not fatal.
    let mut elsewhere = on_disk.clone();
    elsewhere.data_dir = OTHER_DIR.to_string();
    let verified = disk.verify_file(&ctx, "photos".to_string(), "obj".to_string(), elsewhere).await.unwrap();
    assert_eq!(verified.results, vec![CHECK_PART_FILE_NOT_FOUND]);

    // ReadParts answers one entry per requested metadata file and names the part of its name.
    let missing = disk.read_parts(&ctx, "photos".to_string(), vec![format!("obj/{OTHER_DIR}/part.7.meta")]).await.unwrap();
    assert_eq!(missing.len(), 1);
    let info = missing[0].clone().unwrap();
    assert_eq!(info.number, 7, "the part number comes from the name of the metadata file");
    assert!(!info.error.is_empty(), "a part whose metadata cannot be read says why: {info:?}");

    let stored = ObjectPartInfo { number: 2, size: 7, actual_size: 7, mod_time: version.mod_time, ..Default::default() };
    disk.write_all(&ctx, "photos".to_string(), format!("obj/{DATA_DIR}/part.2"), vec![b'y'; 7]).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), format!("obj/{DATA_DIR}/part.2.meta"), stored.encode_msg(Vec::new())).await.unwrap();
    let read = disk.read_parts(&ctx, "photos".to_string(), vec![format!("obj/{DATA_DIR}/part.2.meta")]).await.unwrap();
    let info = read[0].as_ref().unwrap();
    assert_eq!((info.number, info.size, info.actual_size), (2, 7, 7), "the part metadata comes back as it was written");
    assert_eq!(info.mod_time, version.mod_time);
    assert!(info.error.is_empty(), "{:?}", info.error);

    // UpdateMetadata changes the metadata of one version: nothing to update is a bad request, an unknown version is not there.
    let error = disk.update_metadata(&ctx, StoragePath::new("photos", "obj"), FileInfo::default(), UpdateMetadataOpts::default()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "an update without metadata is refused: {error:#}");
    let mut unknown = version.clone();
    unknown.version_id = V2.to_string();
    unknown.metadata = HashMap::from([("author".to_string(), "pavel".to_string())]);
    let error = disk.update_metadata(&ctx, StoragePath::new("photos", "obj"), unknown, UpdateMetadataOpts::default()).await.unwrap_err();
    assert!(is(&error, StorageError::FileVersionNotFound), "{error:#}");

    let mut updated = version.clone();
    updated.metadata = HashMap::from([("author".to_string(), "pavel".to_string())]);
    disk.update_metadata(&ctx, StoragePath::new("photos", "obj"), updated, UpdateMetadataOpts::default()).await.unwrap();
    let read = disk.read_version(&ctx, VersionLoc { path: StoragePath::new("photos", "obj"), ..Default::default() }, ReadOptions::default()).await.unwrap();
    assert_eq!(read.metadata.get("author").map(String::as_str), Some("pavel"), "the user metadata of the version is the one written");
    assert_eq!(read.size, 5, "the update left the payload of the version alone");

    // CleanAbandonedData drops the UUID-named data directories the metadata of the object does not reference.
    disk.write_all(&ctx, "photos".to_string(), format!("obj/{OTHER_DIR}/part.1"), b"orphan".to_vec()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), "obj/not-a-uuid/part.1".to_string(), b"kept".to_vec()).await.unwrap();
    disk.clean_abandoned_data(&ctx, "photos".to_string(), "obj".to_string()).await.unwrap();
    assert!(!drive.directory.join("photos").join("obj").join(OTHER_DIR).exists(), "the stray data directory of the object is gone");
    assert!(!drive.directory.join("photos").join("obj").join(DATA_DIR).exists(), "so is the one the metadata stopped naming");
    assert!(drive.directory.join("photos").join("obj").join("not-a-uuid").exists(), "a directory with a name that is not a version id is none of its business");
    disk.clean_abandoned_data(&ctx, String::new(), String::new()).await.unwrap();
}

#[tokio::test]
async fn a_drive_deletes_and_moves_the_files_and_versions_of_a_bucket() {
    let drive = drive("moves", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    // Delete takes the file and the parents that became empty with it.
    disk.write_all(&ctx, "photos".to_string(), "a/b/c.txt".to_string(), b"x".to_vec()).await.unwrap();
    disk.delete(&ctx, "photos".to_string(), "a/b/c.txt".to_string(), DeleteOptions::default()).await.unwrap();
    assert!(!drive.directory.join("photos").join("a").exists(), "the empty parents of the file go with it");

    // DeleteBulk takes the files only: it is the fast path of multipart cleanup.
    disk.write_all(&ctx, "photos".to_string(), "m/one".to_string(), b"1".to_vec()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), "m/two".to_string(), b"2".to_vec()).await.unwrap();
    disk.delete_bulk(&ctx, "photos".to_string(), vec!["m/one".to_string(), "m/two".to_string()]).await.unwrap();
    assert!(!drive.directory.join("photos").join("m").join("one").exists());
    assert!(drive.directory.join("photos").join("m").exists(), "a bulk delete leaves the parent directory alone");
    let error = disk.delete_bulk(&ctx, "nowhere".to_string(), vec!["one".to_string()]).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // RenameFile moves a file; a file and a directory are not the same kind of thing.
    disk.write_all(&ctx, "photos".to_string(), "from.txt".to_string(), b"body".to_vec()).await.unwrap();
    disk.rename_file(&ctx, RenameMove { src: StoragePath::new("photos", "from.txt"), dst: StoragePath::new("photos", "to.txt") }).await.unwrap();
    assert_eq!(disk.read_all(&ctx, "photos".to_string(), "to.txt".to_string()).await.unwrap(), b"body".to_vec());
    let error = disk.rename_file(&ctx, RenameMove { src: StoragePath::new("photos", "to.txt"), dst: StoragePath::new("photos", "folder/") }).await.unwrap_err();
    assert!(is(&error, StorageError::FileAccessDenied), "a file is not renamed onto a directory: {error:#}");

    // RenamePart moves a part and writes its metadata next to it.
    disk.write_all(&ctx, "photos".to_string(), "stage/part.1".to_string(), b"part".to_vec()).await.unwrap();
    disk.rename_part(&ctx, RenameMove { src: StoragePath::new("photos", "stage/part.1"), dst: StoragePath::new("photos", "upload/part.1") }, b"meta".to_vec(), String::new()).await.unwrap();
    assert_eq!(disk.read_all(&ctx, "photos".to_string(), "upload/part.1".to_string()).await.unwrap(), b"part".to_vec());
    assert_eq!(disk.read_all(&ctx, "photos".to_string(), "upload/part.1.meta".to_string()).await.unwrap(), b"meta".to_vec());
    let error = disk.rename_part(&ctx, RenameMove { src: StoragePath::new("photos", "stage/"), dst: StoragePath::new("photos", "upload/") }, Vec::new(), String::new()).await.unwrap_err();
    assert!(is(&error, StorageError::FileAccessDenied), "RenamePart moves a file, never a directory: {error:#}");

    // RenameData puts the staged version of an object into its place and counts as a write of the drive.
    let staged = inline_version("photos", "staged/obj", V1, b"hello");
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "staged/obj"), staged.clone()).await.unwrap();
    let writes = disk.total_writes.load(Ordering::SeqCst);
    let response = disk
        .rename_data(&ctx, RenameMove { src: StoragePath::new("photos", "staged/obj"), dst: StoragePath::new("photos", "moved/obj") }, staged.clone(), RenameOptions::default())
        .await
        .unwrap();
    assert!(response.sign.is_empty(), "a version list of one version carries no signature");
    let read = disk.read_version(&ctx, VersionLoc { path: StoragePath::new("photos", "moved/obj"), ..Default::default() }, ReadOptions::default()).await.unwrap();
    assert_eq!((read.version_id.as_str(), read.size), (V1, 5), "the object is where the rename put it");
    assert_eq!(disk.total_writes.load(Ordering::SeqCst), writes + 1, "renaming data is a write of the drive");

    // DeleteVersion counts by what it did: a delete marker is a write, a removed version is a delete.
    let mut marker = inline_version("photos", "gone", V1, b"");
    marker.deleted = true;
    marker.size = 0;
    marker.data = None;
    marker.parts = Vec::new();
    let writes = disk.total_writes.load(Ordering::SeqCst);
    let deletes = disk.total_deletes.load(Ordering::SeqCst);
    let error = disk.delete_version(&ctx, StoragePath::new("photos", "gone"), marker.clone(), DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions::default() }).await.unwrap_err();
    assert!(is(&error, StorageError::FileVersionNotFound), "an object that is not on the drive gets no delete marker unless the request forces one: {error:#}");
    assert_eq!(disk.total_writes.load(Ordering::SeqCst), writes, "a refused DeleteVersion counts no write");
    assert_eq!(disk.total_deletes.load(Ordering::SeqCst), deletes, "a refused DeleteVersion counts no delete");
    disk.delete_version(&ctx, StoragePath::new("photos", "gone"), marker, DeleteVersionOpts { force_del_marker: true, opts: DeleteOptions::default() }).await.unwrap();
    assert!(drive.directory.join("photos").join("gone").join("xl.meta").exists(), "the forced marker is written as the xl.meta of the object");
    assert_eq!(disk.total_writes.load(Ordering::SeqCst), writes + 1, "a delete marker is a write, not a delete");
    assert_eq!(disk.total_deletes.load(Ordering::SeqCst), deletes);

    disk.delete_version(&ctx, StoragePath::new("photos", "moved/obj"), read, DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions::default() }).await.unwrap();
    assert_eq!(disk.total_deletes.load(Ordering::SeqCst), deletes + 1, "removing a version is a delete");
    assert!(!drive.directory.join("photos").join("moved").join("obj").exists(), "the object of the last removed version is gone from the drive");
    let error = disk.read_version(&ctx, VersionLoc { path: StoragePath::new("photos", "moved/obj"), ..Default::default() }, ReadOptions::default()).await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "with its last version gone the object itself is not there anymore: {error:#}");

    // The write of a rename that is being undone is taken back from the counter.
    let staged_again = inline_version("photos", "undo/obj", V2, b"second");
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "undo/obj"), staged_again.clone()).await.unwrap();
    let undo = DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions { undo_write: true, ..Default::default() } };
    let writes = disk.total_writes.load(Ordering::SeqCst);
    disk.delete_version(&ctx, StoragePath::new("photos", "undo/obj"), staged_again, undo).await.unwrap();
    assert_eq!(disk.total_writes.load(Ordering::SeqCst), writes - 1, "an undone write gives one write back");
}