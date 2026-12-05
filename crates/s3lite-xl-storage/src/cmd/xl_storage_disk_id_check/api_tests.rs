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
use s3lite_types::cmd::{new_file_info, DiskInfo, DiskInfoOptions, FileInfo, FileInfoVersions, ObjectPartInfo};
use s3lite_types::cmd::{CHECK_PART_FILE_CORRUPT, CHECK_PART_FILE_NOT_FOUND, CHECK_PART_SUCCESS, CHECK_PART_UNKNOWN, CHECK_PART_VOLUME_NOT_FOUND};
use s3lite_types::cmd::{DeleteOptions, RenameOptions, UpdateMetadataOpts};
use s3lite_types::reloc::erasure::{BitrotVerifier, SHA256, WalkDirOptions};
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
const V3: &str = "55555555-5555-4555-8555-555555555555";
const FORMAT: &str = concat!(
    r#"{"version":"1","format":"xl","id":"d","#,
    r#""xl":{"version":"3","this":"disk-a","sets":[["disk-a"]],"distributionAlgo":"SIPMOD+PARITY"}}"#
);

/// The same layout with the legacy CRCMOD distribution: such a drive still holds xl.json objects of an older format.
const FORMAT_LEGACY: &str = concat!(
    r#"{"version":"1","format":"xl","id":"d","#,
    r#""xl":{"version":"3","this":"disk-a","sets":[["disk-a"]],"distributionAlgo":"CRCMOD"}}"#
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
    inline_block: i64,
    odirect: bool,
    erasure_sd: bool,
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
    /// The inline block of the storage class; the host of the server answers the configured value, which is
    /// 128 KiB while the storage class is not initialized.
    fn inline_block(&self) -> i64 {
        self.inline_block
    }
    /// `globalAPIConfig.odirectEnabled()`: a deployment that keeps direct I/O on for its drives.
    fn odirect_enabled(&self) -> bool {
        self.odirect
    }
    /// `globalIsErasureSD`: the drive stands in a set of SD cards, where the drive itself must not use direct I/O.
    fn is_erasure_sd(&self) -> bool {
        self.erasure_sd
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
    host: Arc<ApiHost>,
    directory: std::path::PathBuf,
    storage: Arc<XlStorage>,
    disk: Arc<XlStorageDiskIDCheck>,
}

impl Drop for Drive {
    fn drop(&mut self) {
        self.disk.disk_ctx.cancel();
        let _ = self.storage.close();
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

/// A drive in a temporary directory. `formatted` writes `format.json` before the drive is opened, which is what makes
/// it a member of a set with an ID the wrapper can remember.
fn drive(tag: &str, formatted: bool) -> Drive {
    drive_with(tag, if formatted { FORMAT } else { "" }, false)
}

/// The same drive with a chosen `format.json` (an empty name formats nothing) and, with `clean_up`, the cleaner of an
/// immediate purge that the server starts when it opens a drive.
fn drive_with(tag: &str, format: &str, clean_up: bool) -> Drive {
    drive_with_inline(tag, format, clean_up, 128 * 1024, false, false)
}

/// The same drive with the inline block of its host answered as `inline_block` (zero or less means the server has
/// no inline block configured at all).
fn drive_with_inline(tag: &str, format: &str, clean_up: bool, inline_block: i64, odirect: bool, erasure_sd: bool) -> Drive {
    let directory = std::env::temp_dir().join(format!("s3lite-xl-api-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    if format != "" {
        std::fs::create_dir_all(directory.join(".s3lite.sys")).unwrap();
        std::fs::write(directory.join(".s3lite.sys/format.json"), format).unwrap();
    }
    let host = Arc::new(ApiHost {
        bus: s3lite_kernel::domain::kernel::pubsub::new(8),
        os: OsMetrics::default(),
        hooks: Hooks::default(),
        inline_block,
        odirect,
        erasure_sd,
    });
    let mut endpoint = new_endpoint(directory.to_str().unwrap()).unwrap();
    (endpoint.pool_idx, endpoint.set_idx, endpoint.disk_idx) = (0, 0, 0);
    let storage = new_xl_storage(endpoint, clean_up, host.clone(), SysDirs::new(".s3lite.sys").unwrap()).unwrap();
    Drive { host, directory, storage: storage.clone(), disk: new_xl_storage_disk_id_check(storage, false) }
}

/// A formatted drive of a deployment that keeps direct I/O on: its writes go through the aligned pool of the drive.
fn drive_odirect(tag: &str) -> Drive {
    drive_with_inline(tag, FORMAT, false, 128 * 1024, true, false)
}

/// A drive of a set of SD cards in a deployment that keeps direct I/O on: the host asks for it, the drive refuses it.
fn drive_sd(tag: &str) -> Drive {
    drive_with_inline(tag, FORMAT, false, 128 * 1024, true, true)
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
    assert!(names.contains(&".s3lite.sys"), "the drive lists every directory that can name a volume, its own system directory included");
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

#[tokio::test]
async fn the_versions_of_an_object_are_removed_one_at_a_time() {
    let drive = drive("versions", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    let first = inline_version("photos", "obj", V1, b"first");
    let second = inline_version("photos", "obj", V2, b"second");
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "obj"), first.clone()).await.unwrap();
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "obj"), second.clone()).await.unwrap();
    let at = |version: &str| VersionLoc { path: StoragePath::new("photos", "obj"), version_id: version.to_string(), ..Default::default() };
    assert_eq!(disk.read_version(&ctx, at(V1), ReadOptions::default()).await.unwrap().size, 5, "the drive holds the first version");
    assert_eq!(disk.read_version(&ctx, at(V2), ReadOptions::default()).await.unwrap().size, 6, "and the second one");

    // DeleteVersions answers one entry per object it was given: the named version goes, the other stays.
    let errors = disk.delete_versions(&ctx, "photos".to_string(), vec![FileInfoVersions { name: "obj".to_string(), versions: vec![first.clone()], ..Default::default() }], DeleteOptions::default()).await;
    assert_eq!(errors.len(), 1, "one answer per object");
    assert!(errors[0].is_none(), "the named version is removed: {:?}", errors[0]);
    let error = disk.read_version(&ctx, at(V1), ReadOptions::default()).await.unwrap_err();
    assert!(is(&error, StorageError::FileVersionNotFound), "the removed version is not there anymore: {error:#}");
    assert_eq!(disk.read_version(&ctx, at(V2), ReadOptions::default()).await.unwrap().size, 6, "the version that was not named stays");
    assert!(drive.directory.join("photos").join("obj").join("xl.meta").exists(), "xl.meta stays while a version is left");

    // A version the metadata does not name is ignored: the call answers no error.
    let ghost = inline_version("photos", "obj", V3, b"ghost");
    let errors = disk.delete_versions(&ctx, "photos".to_string(), vec![FileInfoVersions { name: "obj".to_string(), versions: vec![ghost], ..Default::default() }], DeleteOptions::default()).await;
    assert!(errors[0].is_none(), "a version that is not in the metadata is not an error: {:?}", errors[0]);
    assert_eq!(disk.read_version(&ctx, at(V2), ReadOptions::default()).await.unwrap().size, 6, "and it removed nothing");

    // The last version takes xl.meta and the directory of the object with it.
    let errors = disk.delete_versions(&ctx, "photos".to_string(), vec![FileInfoVersions { name: "obj".to_string(), versions: vec![second], ..Default::default() }], DeleteOptions::default()).await;
    assert!(errors[0].is_none(), "{:?}", errors[0]);
    assert!(!drive.directory.join("photos").join("obj").exists(), "the object of the last removed version is gone");

    // An object without metadata is answered once per requested object.
    let errors = disk.delete_versions(&ctx, "photos".to_string(), vec![
        FileInfoVersions { name: "missing".to_string(), ..Default::default() },
        FileInfoVersions { name: "also-missing".to_string(), ..Default::default() },
    ], DeleteOptions::default()).await;
    assert_eq!(errors.len(), 2, "one answer per object");
    for error in errors {
        let error = error.unwrap();
        assert!(is(&error, StorageError::FileNotFound), "an object that is not on the drive: {error:#}");
    }
}

#[tokio::test]
async fn the_data_directory_of_a_removed_version_leaves_the_object() {
    let drive = drive("datadir", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    // One version keeps its payload in a data directory of its own, the other is inline.
    let mut staged = inline_version("photos", "obj", V1, b"");
    staged.data = None;
    staged.data_dir = DATA_DIR.to_string();
    staged.size = 4;
    staged.parts = vec![ObjectPartInfo { number: 1, size: 4, actual_size: 4, mod_time: staged.mod_time, ..Default::default() }];
    let kept = inline_version("photos", "obj", V2, b"kept");
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "obj"), staged.clone()).await.unwrap();
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "obj"), kept.clone()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), format!("obj/{DATA_DIR}/part.1"), b"data".to_vec()).await.unwrap();
    assert!(drive.directory.join("photos").join("obj").join(DATA_DIR).is_dir(), "the payload of the version lives in its data directory");

    let errors = disk.delete_versions(&ctx, "photos".to_string(), vec![FileInfoVersions { name: "obj".to_string(), versions: vec![staged], ..Default::default() }], DeleteOptions::default()).await;
    assert!(errors[0].is_none(), "{:?}", errors[0]);
    assert!(!drive.directory.join("photos").join("obj").join(DATA_DIR).exists(), "the data directory of the removed version goes with it");
    assert!(drive.directory.join("photos").join("obj").join("xl.meta").exists(), "the object stays for the version that is left");
    assert_eq!(disk.read_version(&ctx, VersionLoc { path: StoragePath::new("photos", "obj"), version_id: V2.to_string(), ..Default::default() }, ReadOptions::default()).await.unwrap().size, 4);
}

#[tokio::test]
async fn an_object_of_a_legacy_drive_is_removed_with_its_xl_json() {
    let drive = drive_with("legacy", FORMAT_LEGACY, false);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), "old/xl.json".to_string(), br#"{"version":"1.0.1","format":"xl"}"#.to_vec()).await.unwrap();

    let errors = disk.delete_versions(&ctx, "photos".to_string(), vec![FileInfoVersions { name: "old".to_string(), ..Default::default() }], DeleteOptions::default()).await;
    assert!(errors[0].is_none(), "the metadata of a legacy object is read from xl.json: {:?}", errors[0]);
    assert!(!drive.directory.join("photos").join("old").exists(), "the whole directory of a legacy object goes, its xl.json with it");

    // DeleteVersion of a legacy object asks nothing of a transition a legacy object cannot hold, and otherwise removes the file.
    disk.write_all(&ctx, "photos".to_string(), "old2/xl.json".to_string(), br#"{"version":"1.0.1","format":"xl"}"#.to_vec()).await.unwrap();
    let mut expiring = inline_version("photos", "old2", V1, b"x");
    expiring.expire_restored = true;
    disk.delete_version(&ctx, StoragePath::new("photos", "old2"), expiring, DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions::default() }).await.unwrap();
    assert!(drive.directory.join("photos").join("old2").join("xl.json").exists(), "a legacy object holds no finished transition, so nothing is removed");

    let gone = inline_version("photos", "old2", V1, b"x");
    disk.delete_version(&ctx, StoragePath::new("photos", "old2"), gone, DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions::default() }).await.unwrap();
    assert!(!drive.directory.join("photos").join("old2").exists(), "without the transition the legacy metadata is deleted");
}

#[tokio::test]
async fn a_directory_of_the_drive_is_listed_with_the_limit_it_was_given() {
    let drive = drive("listing", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    for name in ["tree/a", "tree/b", "tree/c"] {
        disk.write_all(&ctx, "photos".to_string(), name.to_string(), b"x".to_vec()).await.unwrap();
    }
    disk.write_all(&ctx, "photos".to_string(), "tree/nested/deep".to_string(), b"x".to_vec()).await.unwrap();

    let mut all = disk.list_dir(&ctx, String::new(), StoragePath::new("photos", "tree"), -1).await.unwrap();
    all.sort();
    assert_eq!(all, vec!["a".to_string(), "b".to_string(), "c".to_string(), "nested/".to_string()], "a directory entry is named with a trailing slash");

    let limited = disk.list_dir(&ctx, String::new(), StoragePath::new("photos", "tree"), 2).await.unwrap();
    assert_eq!(limited.len(), 2, "the count limits the listing");

    // The original volume of the request has to be accessible before anything is read.
    assert_eq!(disk.list_dir(&ctx, "photos".to_string(), StoragePath::new("photos", "tree"), -1).await.unwrap().len(), 4);
    let error = disk.list_dir(&ctx, "nowhere".to_string(), StoragePath::new("photos", "tree"), -1).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "the request names an original volume that is not there: {error:#}");

    // A directory that is not there in a volume that is: the read error stands as it is.
    let error = disk.list_dir(&ctx, String::new(), StoragePath::new("photos", "not-here"), -1).await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "{error:#}");
    // A directory of a volume that is not there is told by the volume instead.
    let error = disk.list_dir(&ctx, String::new(), StoragePath::new("nowhere", "tree"), -1).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // A canceled context asks the drive for nothing.
    let canceled = Ctx::background().child();
    canceled.cancel();
    let error = disk.list_dir(&canceled, String::new(), StoragePath::new("photos", "tree"), -1).await.unwrap_err();
    assert!(error.to_string().contains("canceled"), "{error:#}");

    // A volume that is not there cannot be removed, forced or not.
    let error = disk.delete_vol(&ctx, "nowhere".to_string(), false).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");
    let error = disk.delete_vol(&ctx, "nowhere".to_string(), true).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");
}

#[tokio::test]
async fn the_cleaner_of_an_immediate_purge_takes_what_it_is_handed_and_stops_with_the_drive() {
    let drive = drive("purge", true);
    let stale = drive.directory.join("purge-me");
    std::fs::create_dir_all(stale.join("inner")).unwrap();
    std::fs::write(stale.join("inner/file"), b"x").unwrap();

    let ctx = Ctx::background().child();
    let storage = drive.storage.clone();
    let running = ctx.clone();
    let cleaner = tokio::spawn(async move { storage.cleanup_trash_immediate_callers(&running).await });

    drive.storage.immediate_purge.send(stale.to_str().unwrap().to_string()).await.unwrap();
    for _ in 0..100 {
        if !stale.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!stale.exists(), "the cleaner removes the directory it was handed, with everything inside it");

    // The cleaner ends with the context of the drive; a second one finds no queue to take.
    ctx.cancel();
    tokio::time::timeout(Duration::from_secs(10), cleaner).await.unwrap().unwrap();
    let storage = drive.storage.clone();
    let idle = Ctx::background();
    tokio::time::timeout(Duration::from_secs(10), storage.cleanup_trash_immediate_callers(&idle)).await.unwrap();

    // A drive opened with the cleaner of the server removes the same way without being asked for it.
    let started = drive_with("purge-started", FORMAT, true);
    let stale = started.directory.join("purge-too");
    std::fs::create_dir_all(&stale).unwrap();
    started.storage.immediate_purge.send(stale.to_str().unwrap().to_string()).await.unwrap();
    for _ in 0..100 {
        if !stale.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!stale.exists(), "the cleaner the drive started itself takes the directory");
}

// --- what the wrapper counts, reports and traces about the calls it lets through ---------------------

#[tokio::test]
async fn the_calls_of_a_drive_are_counted_timed_and_reported_as_its_metrics() {
    let drive = drive("metrics", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();

    disk.begin(&ctx, StorageMetric::ReadAll, &["bucket", "obj"]).unwrap().finish(7, Ok(())).unwrap();

    let metrics = disk.get_metrics();
    assert_eq!(metrics.api_calls.get("ReadAll").copied(), Some(1), "the call of the drive is counted");
    assert_eq!(metrics.last_minute.len(), STORAGE_METRIC_NAMES.len(), "every counted call reports a latency");
    assert_eq!(metrics.last_minute["ReadAll"].n, 1, "the call of the drive is timed once");
    assert_eq!((metrics.total_errors_availability, metrics.total_errors_timeout), (0, 0), "a call that answered is no error");

    // A faulty answer is counted at once: only the per-call part of the report is cached.
    let faulty: Error = StorageError::FaultyDisk.into();
    disk.update_storage_metrics(StorageMetric::ReadAll, &[])(0, Some(&faulty));
    let cached = disk.get_metrics();
    assert_eq!(cached.api_calls.get("ReadAll").copied(), Some(1), "the report is refreshed at most every five seconds");
    assert_eq!(cached.total_errors_availability, 1, "the error counters are read live, never cached");

    let mut info = DiskInfo::default();
    disk.fill_metrics(&mut info, false);
    assert!(info.metrics.api_calls.is_empty(), "the per-call metrics are only taken when they are asked for");
    assert_eq!(info.metrics.total_errors_availability, 1, "the counters of the drive are always set");

    disk.add_writes(2);
    disk.add_deletes(1);
    disk.fill_metrics(&mut info, true);
    assert_eq!(info.metrics.api_calls.get("ReadAll").copied(), Some(1), "the cached report is filled in when it is asked for");
    assert_eq!((info.metrics.total_writes, info.metrics.total_deletes), (2, 1), "what the drive wrote and deleted is counted");
}

#[tokio::test]
async fn the_disk_info_of_a_drive_must_come_from_the_drive_whose_id_is_remembered() {
    let drive = drive("disk-info", true);
    let disk = drive.disk.clone();
    let ctx = Ctx::background();

    // Nothing is remembered yet: whatever the drive reports about itself is accepted.
    let mut info = DiskInfo::default();
    disk.disk_info_outcome(&ctx, DiskInfoOptions::default(), &mut info).await.unwrap();
    assert_eq!(info.id, DISK_ID, "format.json names this drive");
    assert_eq!(info.mount_path, drive.directory.to_str().unwrap(), "the drive reports the directory it is in");
    assert!(!info.healing, "a formatted drive heals nothing");

    // A drive that is not the one remembered is refused.
    disk.set_disk_id("disk-b");
    let error = disk.disk_info_outcome(&ctx, DiskInfoOptions::default(), &mut info).await.unwrap_err();
    assert!(is(&error, StorageError::DiskNotFound), "the drive is not the one remembered: {error:#}");

    disk.set_disk_id(DISK_ID);
    disk.disk_info_outcome(&ctx, DiskInfoOptions::default(), &mut info).await.unwrap();
    assert_eq!(info.id, DISK_ID, "the remembered ID is the one the drive reports");

    // A call that asks for nothing gets nothing.
    let mut asked_for_nothing = DiskInfo::default();
    disk.disk_info_outcome(&ctx, DiskInfoOptions { no_op: true, ..Default::default() }, &mut asked_for_nothing).await.unwrap();
    assert_eq!(asked_for_nothing.id, "", "no_op does not ask the drive at all");

    // A faulty drive is reported as faulty, without being asked.
    disk.health.faulty.store(true, Ordering::SeqCst);
    let error = disk.disk_info_outcome(&ctx, DiskInfoOptions::default(), &mut asked_for_nothing).await.unwrap_err();
    assert!(is(&error, StorageError::FaultyDisk), "{error:#}");
}

#[tokio::test]
async fn a_call_made_inside_a_tracked_call_is_counted_but_not_tracked_again() {
    let drive = drive("nested-call", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();

    let outer = disk.begin(&ctx, StorageMetric::Delete, &["bucket"]).unwrap();
    assert_eq!(disk.waiting_calls(), 1, "the call of the server is tracked");
    assert!(outer.ctx.value::<Arc<HealthDiskCtxValue>>().is_some(), "the tracked context carries the health of the drive");

    let inner = disk.begin(&outer.ctx, StorageMetric::ReadAll, &["bucket"]).unwrap();
    assert_eq!(disk.waiting_calls(), 1, "a call made while a tracked call is on the way is not tracked again");
    assert_eq!(inner.timeout, Duration::from_secs(30), "the deadline of the drive still applies to it");
    inner.finish(0, Ok(())).unwrap();
    assert_eq!(disk.waiting_calls(), 1, "ending the inner call takes nothing from the wait");

    outer.finish(0, Ok(())).unwrap();
    assert_eq!(disk.waiting_calls(), 0, "the tracked call ends the wait");
    assert_eq!(disk.api_calls[StorageMetric::ReadAll as usize].load(Ordering::SeqCst), 1, "the inner call is counted all the same");
}

#[tokio::test]
async fn a_finished_call_of_a_drive_is_published_to_the_storage_trace() {
    let drive = drive("trace", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);

    let (sender, mut receiver) = tokio::sync::mpsc::channel(8);
    let done = tokio_util::sync::CancellationToken::new().drop_guard();
    drive.host.trace().subscribe(crate::admin_types::TRACE_STORAGE, sender, done.token().clone(), None).unwrap();

    let missing: Error = StorageError::FileNotFound.into();
    disk.update_storage_metrics(StorageMetric::ReadXL, &["bucket", "obj/one"])(7, Some(&missing));
    disk.update_storage_metrics(StorageMetric::ReadAll, &[])(3, None);

    let event = receiver.recv().await.unwrap();
    assert_eq!(event.func_name, "storage.ReadXL", "the trace names the counted call of the drive");
    assert_eq!(event.path, format!("{} bucket obj/one", drive.directory.to_str().unwrap()), "the drive and the paths of the call travel with it");
    assert_eq!(event.bytes, 7, "the call moved seven bytes");
    assert_eq!(event.error, missing.to_string(), "the error of the call is told as it is");
    assert_eq!(event.custom.get("total-errs-availability").map(String::as_str), Some("0"), "the error counters of the drive go with the event");

    let event = receiver.recv().await.unwrap();
    assert_eq!(event.func_name, "storage.ReadAll", "a call of another kind is named by its own metric");
    assert_eq!(event.error, "", "a call that answered carries no error");
    assert_eq!(event.path, drive.directory.to_str().unwrap(), "a call without paths names only the drive");
    assert_eq!(event.bytes, 3);
}

#[tokio::test]
async fn the_host_of_library_use_answers_with_the_pre_start_defaults() {
    let drive = drive("host-defaults", true);
    let host = crate::host::DefaultXlStorageHost::default();

    assert_eq!(host.drive_max_timeout(), Duration::from_secs(30), "the pre-start timeout of a call of a drive");
    assert_eq!(host.inline_block(), 128 * 1024, "an object up to 128 KiB is stored inline");
    assert_eq!(host.root_disk_threshold(), 0, "the device check decides what a root disk is");
    assert!(host.scanner_should_sleep(), "the scanner throttles between folders");
    assert_eq!(host.local_node_name(), "", "the library host names no node");
    assert!(!host.is_testing() && !host.is_cicd() && !host.is_erasure_sd(), "the library host is neither a test nor a CI run");
    assert!(!host.fs_osync() && !host.odirect_enabled(), "no extra durability is asked for by default");
    assert!(host.get_byte_buffer(16).is_empty(), "a buffer is handed out empty");
    assert_eq!(host.trace().subscribers(), 0, "nobody listens to the trace of a library host");
    assert!(host.os_metrics().report().life_time_ops.is_none(), "no OS call of this host is counted yet");

    let (updates, mut received) = tokio::sync::mpsc::channel(1);
    let request = crate::host::NsScanRequest {
        cache: s3lite_types::reloc::usage_cache::DataUsageCache::default(),
        updates: Some(updates),
        scan_mode: crate::admin_types::HEAL_NORMAL_SCAN,
        we_sleep: Arc::new(|| true),
    };
    let error = host.ns_scanner(&drive.storage, &Ctx::background(), request).await.unwrap_err();
    assert_eq!(error.to_string(), "data scanner is not installed", "without the server a scan is refused");
    assert!(received.recv().await.is_none(), "the entries channel of a refused scan is closed");

    let error = host.walk_dir(&drive.storage, &Ctx::background(), WalkDirOptions::default(), Box::new(tokio::io::sink())).await.unwrap_err();
    assert_eq!(error.to_string(), "directory walker is not installed", "without the server a listing is refused");
}

// --- RenameData: the drive writes the new metadata of an object and moves it into its final place -------

/// A rename inside one volume: `from` is the name the object layer staged the object under.
fn rename_within(volume: &str, from: &str, to: &str) -> RenameMove {
    RenameMove { src: StoragePath::new(volume, from), dst: StoragePath::new(volume, to) }
}

/// A version whose payload lives in a data directory of its own instead of inline in `xl.meta`.
fn staged_version(volume: &str, name: &str, version_id: &str, data_dir: &str) -> FileInfo {
    let mut info = inline_version(volume, name, version_id, b"");
    info.data = None;
    info.data_dir = data_dir.to_string();
    info.size = 4;
    info.parts = vec![ObjectPartInfo { number: 1, size: 4, actual_size: 4, mod_time: info.mod_time, ..Default::default() }];
    info
}

/// One version of an object as the drive answers it; an empty `version_id` asks for the current one.
async fn read_one(disk: &XlStorageDiskIDCheck, ctx: &Ctx, volume: &str, name: &str, version_id: &str) -> FileInfo {
    disk.read_version(ctx, VersionLoc { path: StoragePath::new(volume, name), version_id: version_id.to_string(), ..Default::default() }, ReadOptions::default()).await.unwrap()
}

#[tokio::test]
async fn a_rename_writes_the_metadata_of_an_object_under_its_final_name() {
    let drive = drive("rename-new", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    let staged = inline_version("photos", ".tmp/one", V1, b"hello");
    disk.write_metadata(&ctx, "photos".to_string(), StoragePath::new("photos", ".tmp/one"), staged.clone()).await.unwrap();

    let res = disk.rename_data(&ctx, rename_within("photos", ".tmp/one", "a/b.txt"), staged, RenameOptions::default()).await.unwrap();
    assert_eq!(res.old_data_dir, "", "nothing was replaced, so the caller has nothing to purge");
    assert!(res.sign.is_empty(), "the answer of a rename carries no signature");

    let read = read_one(&disk, &ctx, "photos", "a/b.txt", "").await;
    assert_eq!(read.name, "a/b.txt", "the object answers under its final name");
    assert_eq!(read.version_id, V1);
    assert_eq!(read.size, 5);
    assert!(drive.directory.join("photos/a/b.txt/xl.meta").is_file(), "the metadata now lives under the final name");
    assert!(!drive.directory.join("photos/.tmp/one").exists(), "the emptied directory of the staged name is taken away");
}

#[tokio::test]
async fn a_rename_that_replaces_a_version_keeps_the_metadata_of_the_replaced_one_as_a_backup() {
    let drive = drive("rename-overwrite", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    let replaced = staged_version("photos", "obj", "", DATA_DIR);
    disk.write_metadata(&ctx, "photos".to_string(), StoragePath::new("photos", "obj"), replaced).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), format!("obj/{DATA_DIR}/part.1"), b"data".to_vec()).await.unwrap();

    let fresh = inline_version("photos", "obj", "", b"fresh");
    let res = disk.rename_data(&ctx, rename_within("photos", ".tmp/two", "obj"), fresh, RenameOptions::default()).await.unwrap();
    assert_eq!(res.old_data_dir, DATA_DIR, "the caller is told which data directory it has to purge");

    assert!(drive.directory.join(format!("photos/obj/{DATA_DIR}/xl.meta.bkp")).is_file(), "the metadata of the replaced version is kept inside its own data directory");
    assert!(drive.directory.join(format!("photos/obj/{DATA_DIR}/part.1")).is_file(), "its payload stays until the caller purges it");
    let read = read_one(&disk, &ctx, "photos", "obj", "").await;
    assert_eq!(read.size, 5, "the object now answers with the version that replaced the old one");
}

#[tokio::test]
async fn a_rename_moves_the_data_directory_of_an_object_that_is_not_inline() {
    let drive = drive("rename-data", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    // A healed object keeps its payload in a data directory: the rename moves the directory, not the bytes.
    let mut healed = staged_version("photos", "obj", V1, DATA_DIR);
    healed.set_healing();
    disk.write_all(&ctx, "photos".to_string(), format!(".tmp/three/{DATA_DIR}/part.1"), b"data".to_vec()).await.unwrap();

    let res = disk.rename_data(&ctx, rename_within("photos", ".tmp/three", "obj"), healed, RenameOptions::default()).await.unwrap();
    assert_eq!(res.old_data_dir, "", "healing replaces the object where it stands, so nothing of it is purged");

    assert!(drive.directory.join(format!("photos/obj/{DATA_DIR}/part.1")).is_file(), "the payload moved with the metadata into the object directory");
    assert!(!drive.directory.join(format!("photos/.tmp/three/{DATA_DIR}")).exists(), "the staged data directory is gone");
    let read = read_one(&disk, &ctx, "photos", "obj", V1).await;
    assert_eq!(read.data_dir, DATA_DIR, "the version names the data directory that holds its payload");
    assert_eq!(read.size, 4);
}

#[tokio::test]
async fn a_rename_into_a_name_that_is_already_a_file_of_the_bucket_is_refused() {
    let drive = drive("rename-not-dir", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    std::fs::write(drive.directory.join("photos/loose"), b"x").unwrap();

    let staged = inline_version("photos", "loose", V1, b"hello");
    let error = disk.rename_data(&ctx, rename_within("photos", ".tmp/four", "loose"), staged, RenameOptions::default()).await.unwrap_err();
    assert!(is(&error, StorageError::FileAccessDenied), "{error:#}");
    assert!(drive.directory.join("photos/loose").is_file(), "the file that was in the way is left alone");
    assert!(!drive.directory.join("photos/.tmp/four").exists(), "nothing was staged for a rename that was refused");
}

#[tokio::test]
async fn a_rename_onto_a_legacy_object_moves_its_old_payload_into_the_legacy_directory() {
    let drive = drive_with("rename-legacy-parts", FORMAT_LEGACY, false);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    std::fs::create_dir_all(drive.directory.join("photos/old")).unwrap();
    std::fs::write(drive.directory.join("photos/old/part.1"), b"legacy payload").unwrap();
    std::fs::write(drive.directory.join("photos/old/keep.txt"), b"other").unwrap();

    let staged = inline_version("photos", "old", V1, b"new");
    let res = disk.rename_data(&ctx, rename_within("photos", ".tmp/five", "old"), staged, RenameOptions::default()).await.unwrap();
    assert_eq!(res.old_data_dir, "", "a legacy object has no data directory of its own to purge");

    assert!(drive.directory.join("photos/old/legacy/part.1").is_file(), "the payload of the older format is kept under the legacy directory");
    assert!(drive.directory.join("photos/old/legacy/keep.txt").is_file(), "every entry of the object directory is moved, not only the parts");
    assert!(drive.directory.join("photos/old/xl.meta").is_file(), "the object answers with xl.meta from now on");
    assert_eq!(read_one(&disk, &ctx, "photos", "old", V1).await.size, 3, "the version that was renamed in is the current one");
}

#[tokio::test]
async fn a_rename_onto_a_legacy_xl_json_object_keeps_it_as_a_legacy_version() {
    let drive = drive_with("rename-legacy-json", FORMAT_LEGACY, false);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), "old2/xl.json".to_string(), br#"{"version":"1.0.1","format":"xl","metadata":{"dataDir":"legacy"}}"#.to_vec()).await.unwrap();

    let staged = inline_version("photos", "old2", V1, b"new");
    let res = disk.rename_data(&ctx, rename_within("photos", ".tmp/six", "old2"), staged, RenameOptions::default()).await.unwrap();
    assert_eq!(res.old_data_dir, "", "the legacy content is preserved, never purged by the rename");

    assert!(!drive.directory.join("photos/old2/xl.json").exists(), "xl.json is renamed into xl.meta and then replaced by the new metadata");
    assert!(!drive.directory.join("photos/old2/legacy").exists(), "there is no old payload to move, so no legacy directory is made");
    assert_eq!(read_one(&disk, &ctx, "photos", "old2", V1).await.size, 3, "the version that was renamed in is the current one");
}

#[tokio::test]
async fn a_rename_onto_an_object_with_many_versions_keeps_every_one_of_them() {
    let drive = drive("rename-many", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    for i in 0..12u32 {
        let id = format!("{i:08x}-1111-4111-8111-111111111111");
        let version = inline_version("photos", "many", &id, b"x");
        disk.write_metadata(&ctx, "photos".to_string(), StoragePath::new("photos", "many"), version).await.unwrap();
    }

    let staged = inline_version("photos", "many", V3, b"new");
    let res = disk.rename_data(&ctx, rename_within("photos", ".tmp/seven", "many"), staged, RenameOptions::default()).await.unwrap();
    assert_eq!(res.old_data_dir, "", "a version with an id of its own replaces nothing");

    assert_eq!(read_one(&disk, &ctx, "photos", "many", V3).await.size, 3, "the renamed version is there");
    assert_eq!(read_one(&disk, &ctx, "photos", "many", "00000000-1111-4111-8111-111111111111").await.size, 1, "the versions written before it are all kept");
}

#[tokio::test]
async fn a_rename_out_of_the_multipart_volume_removes_the_directory_it_staged_in() {
    let drive = drive("rename-multipart", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    let staged_volume = drive.storage.sys.multipart().to_string();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    let staged = inline_version(&staged_volume, "photos/upload-1", V1, b"hello");
    let mv = RenameMove { src: StoragePath::new(staged_volume.as_str(), "photos/upload-1"), dst: StoragePath::new("photos", "obj-nine") };
    disk.rename_data(&ctx, mv, staged, RenameOptions::default()).await.unwrap();

    assert!(drive.directory.join("photos/obj-nine/xl.meta").is_file(), "the part of an upload becomes an object of the bucket");
    assert!(!drive.directory.join(format!("{staged_volume}/photos/upload-1")).exists(), "the directory the upload staged in is removed with the metadata that moved out of it");
}

// --- The read calls of the drive itself: what one read asks the disk for ----------------------------

/// A version of a versioned object whose payload sits in `xl.meta` and whose metadata names a data directory:
/// the state of an object written without the inline-data marker, which the drive has to resolve on read.
fn inline_part_version(name: &str, version_id: &str, data_dir: &str, payload: &[u8]) -> FileInfo {
    let mut info = inline_version("photos", name, version_id, payload);
    info.data_dir = data_dir.to_string();
    info
}

/// One version as the drive itself answers it; `read_data` asks for the payload along with the metadata.
async fn one_version(storage: &XlStorage, ctx: &Ctx, name: &str, version_id: &str, read_data: bool) -> Result<FileInfo> {
    let loc = VersionLoc { path: StoragePath::new("photos", name), version_id: version_id.to_string(), ..Default::default() };
    storage.read_version(ctx, &loc, ReadOptions { read_data, ..Default::default() }).await
}

/// The `xl.meta` of `name` written by the drive itself.
async fn put_version(storage: &XlStorage, ctx: &Ctx, name: &str, version: FileInfo) {
    storage.write_metadata(ctx, MetaTarget { origvolume: "", volume: "photos", path: name }, version).await.unwrap();
}

/// A plain file of the volume: `<drive>/<volume>/<name>` holds `bytes`.
fn put_file(directory: &std::path::Path, volume: &str, name: &str, bytes: &[u8]) {
    let path = directory.join(volume).join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, bytes).unwrap();
}

#[tokio::test]
async fn a_read_of_a_version_names_what_the_drive_cannot_find() {
    let drive = drive("read-missing", true);
    let storage = drive.storage.clone();
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();

    // The original volume of a request has to exist before the drive is asked for anything.
    let loc = VersionLoc { path: StoragePath::new("photos", "one"), origvolume: "gone".to_string(), ..Default::default() };
    let error = storage.read_version(&ctx, &loc, ReadOptions::default()).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // A volume name that can name no directory is refused without touching the disk.
    for volume in ["", ".", "..", "../etc"] {
        let loc = VersionLoc { path: StoragePath::new(volume, "one"), ..Default::default() };
        let error = storage.read_version(&ctx, &loc, ReadOptions::default()).await.unwrap_err();
        assert!(is(&error, StorageError::VolumeNotFound), "{volume:?}: {error:#}");
    }

    // A name segment longer than the file system allows is refused before the path is opened.
    let loc = VersionLoc { path: StoragePath::new("photos", &"x".repeat(256)), ..Default::default() };
    let error = storage.read_version(&ctx, &loc, ReadOptions::default()).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");

    // A volume of a legal name that the drive does not hold: the object is missing because its bucket is.
    let loc = VersionLoc { path: StoragePath::new("no-such-volume", "one"), ..Default::default() };
    let error = storage.read_version(&ctx, &loc, ReadOptions::default()).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // The current version of a missing object is a missing file; a version named by its id is a missing version.
    let error = storage.read_version(&ctx, &VersionLoc { path: StoragePath::new("photos", "one"), ..Default::default() }, ReadOptions::default()).await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "{error:#}");
    let error = storage.read_version(&ctx, &VersionLoc { path: StoragePath::new("photos", "one"), version_id: V1.to_string(), ..Default::default() }, ReadOptions::default()).await.unwrap_err();
    assert!(is(&error, StorageError::FileVersionNotFound), "{error:#}");
}

#[tokio::test]
async fn a_read_that_asks_for_the_payload_returns_the_inline_data_of_a_version() {
    let drive = drive("read-inline", true);
    let storage = drive.storage.clone();
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    put_version(&storage, &ctx, "small.txt", inline_version("photos", "small.txt", V1, b"body")).await;

    // Without the payload the drive answers the metadata alone.
    let meta = one_version(&storage, &ctx, "small.txt", V1, false).await.unwrap();
    assert_eq!((meta.size, meta.name.as_str(), meta.version_id.as_str()), (4, "small.txt", V1));
    assert!(meta.data.is_none(), "the payload stays in xl.meta until it is asked for");

    // With the payload it comes back, and the version is reported as inline: no part file of it exists.
    let full = one_version(&storage, &ctx, "small.txt", V1, true).await.unwrap();
    assert_eq!(full.data.as_deref(), Some(&b"body"[..]), "the payload of an inline version is read along");
    assert!(full.inline_data(), "the drive marks the version inline, so no later read looks for a part file");
}

#[tokio::test]
async fn a_delete_marker_asked_for_with_its_payload_answers_without_one() {
    let drive = drive("read-marker", true);
    let storage = drive.storage.clone();
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();

    let mut marker = new_file_info("gone.txt", 4, 2);
    marker.volume = "photos".to_string();
    marker.name = "gone.txt".to_string();
    marker.version_id = V1.to_string();
    marker.deleted = true;
    marker.mod_time = Timestamp::from_secs_nanos(1_700_000_000, 0);
    put_version(&storage, &ctx, "gone.txt", marker).await;

    let read = one_version(&storage, &ctx, "gone.txt", V1, true).await.unwrap();
    assert!(read.deleted, "the marker is still a marker when its data is asked for");
    assert_eq!(read.size, 0);
    assert!(read.data.is_none(), "a delete marker has no payload");
    assert!(!read.inline_data(), "healing a delete marker does not manufacture an inline-data key for it");
}

#[tokio::test]
async fn the_part_of_a_small_version_on_the_disk_is_read_along_with_the_metadata() {
    let drive = drive("read-part", true);
    let storage = drive.storage.clone();
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    put_version(&storage, &ctx, "obj", inline_part_version("obj", V1, DATA_DIR, b"stale")).await;
    put_file(&drive.directory, "photos", &format!("obj/{DATA_DIR}/part.1"), b"on disk");

    let read = one_version(&storage, &ctx, "obj", V1, true).await.unwrap();
    assert_eq!(read.data.as_deref(), Some(&b"on disk"[..]), "the part on the disk wins over the copy kept in xl.meta");
    assert!(!read.inline_data(), "the payload of this version is on the disk, not in its metadata");
}

#[tokio::test]
async fn a_version_that_names_a_part_the_drive_does_not_have_is_a_missing_file() {
    let drive = drive("read-part-gone", true);
    let storage = drive.storage.clone();
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    put_version(&storage, &ctx, "obj", staged_version("photos", "obj", V1, DATA_DIR)).await;

    let error = one_version(&storage, &ctx, "obj", V1, true).await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "{error:#}");

    // The same metadata is read without a complaint as long as the payload is not asked for.
    assert_eq!(one_version(&storage, &ctx, "obj", V1, false).await.unwrap().size, 4);
}

#[tokio::test]
async fn a_part_bigger_than_the_inline_block_of_the_host_is_not_read_along() {
    let drive = drive("read-part-big", true);
    let storage = drive.storage.clone();
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();

    let mut version = inline_part_version("obj", V1, DATA_DIR, b"stale");
    version.size = 600 * 1024;
    version.parts = vec![ObjectPartInfo { number: 1, size: 600 * 1024, actual_size: 600 * 1024, mod_time: version.mod_time, ..Default::default() }];
    put_version(&storage, &ctx, "obj", version).await;
    put_file(&drive.directory, "photos", &format!("obj/{DATA_DIR}/part.1"), &vec![b'x'; 600 * 1024]);

    let read = one_version(&storage, &ctx, "obj", V1, true).await.unwrap();
    assert!(read.data.is_none(), "a shard bigger than the inline block is left on the disk for the object layer to stream");
}

#[tokio::test]
async fn a_host_without_an_inline_block_falls_back_to_one_hundred_twenty_eight_kibibytes() {
    let drive = drive_with_inline("read-inline-block", FORMAT, false, 0, false, false);
    let storage = drive.storage.clone();
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    put_version(&storage, &ctx, "obj", inline_part_version("obj", V1, DATA_DIR, b"stale")).await;
    put_file(&drive.directory, "photos", &format!("obj/{DATA_DIR}/part.1"), b"on disk");

    let read = one_version(&storage, &ctx, "obj", V1, true).await.unwrap();
    assert_eq!(read.data.as_deref(), Some(&b"on disk"[..]), "an unset inline block still reads a small part along, so it is not read as zero");
}

#[tokio::test]
async fn the_payload_of_a_transitioned_or_multi_part_object_is_not_read_along() {
    let drive = drive("read-no-part", true);
    let storage = drive.storage.clone();
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();

    // A transitioned object: its content lives on another tier, not on this drive.
    let mut moved = inline_part_version("moved", V1, DATA_DIR, b"stale");
    moved.transition_status = "GLACIER".to_string();
    put_version(&storage, &ctx, "moved", moved).await;
    put_file(&drive.directory, "photos", &format!("moved/{DATA_DIR}/part.1"), b"on disk");
    let read = one_version(&storage, &ctx, "moved", V1, true).await.unwrap();
    assert!(read.data.is_none(), "a transitioned version is never read from the part left behind");

    // An object of more than one part: its payload is streamed, not carried in the metadata answer.
    let mut many = inline_part_version("many", V1, DATA_DIR, b"stale");
    many.size = 8;
    many.parts = vec![
        ObjectPartInfo { number: 1, size: 4, actual_size: 4, mod_time: many.mod_time, ..Default::default() },
        ObjectPartInfo { number: 2, size: 4, actual_size: 4, mod_time: many.mod_time, ..Default::default() },
    ];
    put_version(&storage, &ctx, "many", many).await;
    put_file(&drive.directory, "photos", &format!("many/{DATA_DIR}/part.1"), b"on disk");
    let read = one_version(&storage, &ctx, "many", V1, true).await.unwrap();
    assert!(read.data.is_none(), "only an object of exactly one part has its payload read along");
}

#[tokio::test]
async fn a_raw_read_of_the_drive_reads_a_whole_file_and_refuses_what_is_not_one() {
    let drive = drive("read-all", true);
    let storage = drive.storage.clone();
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    storage.write_all(&ctx, "photos", "short.txt", b"body".to_vec()).await.unwrap();
    let big: Vec<u8> = (0..5_000).map(|index| (index % 251) as u8).collect();
    storage.write_all(&ctx, "photos", "big.bin", big.clone()).await.unwrap();
    std::fs::create_dir_all(drive.directory.join("photos").join("a-dir")).unwrap();

    // A file up to the pooled metadata buffer and a file above it are both read whole.
    assert_eq!(storage.read_all(&ctx, "photos", "short.txt").await.unwrap(), b"body".to_vec());
    assert_eq!(storage.read_all(&ctx, "photos", "big.bin").await.unwrap(), big, "a file bigger than the pooled buffer is read whole as well");

    // A directory opens but is not a file: the read answers as for a missing file.
    let error = storage.read_all(&ctx, "photos", "a-dir").await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "{error:#}");

    // A call that is already over is refused before the disk is touched.
    let canceled = Ctx::background().child();
    canceled.cancel();
    let error = storage.read_all(&canceled, "photos", "short.txt").await.unwrap_err();
    assert!(error.to_string().contains("canceled"), "{error:#}");

    // A volume that can name no directory, and a name the file system cannot hold, are refused outright.
    for volume in ["", ".."] {
        let error = storage.read_all(&canceled, volume, "short.txt").await.unwrap_err();
        assert!(is(&error, StorageError::VolumeNotFound), "{volume:?}: {error:#}");
    }
    let error = storage.read_all(&ctx, "photos", &"y".repeat(256)).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");
}

#[tokio::test]
async fn a_raw_read_names_the_reason_a_file_cannot_be_opened() {
    let drive = drive("read-open", true);
    let storage = drive.storage.clone();
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    storage.write_all(&ctx, "photos", "notes.txt", b"body".to_vec()).await.unwrap();

    // A file below a volume the drive does not hold is missing because the volume is.
    let error = storage.read_all(&ctx, "no-such-volume", "notes.txt").await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // A missing file below an existing volume, and a path that walks below a file, both answer a missing file.
    let error = storage.read_all(&ctx, "photos", "gone.txt").await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "{error:#}");
    let error = storage.read_all(&ctx, "photos", "notes.txt/below").await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "{error:#}");

    // The system directory of the drive skips the access check: nothing below it is ever a missing volume.
    let error = storage.read_all(&ctx, ".s3lite.sys", "no-such-file").await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "{error:#}");

    // An error the drive has no mapping for is the error of the disk itself.
    std::os::unix::fs::symlink("loop", drive.directory.join("photos").join("loop")).unwrap();
    let error = storage.read_all(&ctx, "photos", "loop").await.unwrap_err();
    assert!(!is(&error, StorageError::FileNotFound) && !is(&error, StorageError::VolumeNotFound), "{error:#}");
    assert!(error.to_string().contains("os error 40"), "a symbolic link that names itself is the open error of the disk: {error:#}");
}

#[tokio::test]
async fn the_format_of_an_opened_drive_is_answered_from_the_cache_of_its_open() {
    let formatted = drive("read-format", true);
    let storage = formatted.storage.clone();
    let ctx = Ctx::background();

    assert_eq!(storage.read_all(&ctx, ".s3lite.sys", "format.json").await.unwrap(), FORMAT.as_bytes().to_vec(), "the format read when the drive was opened is what the drive answers");
    put_file(&formatted.directory, ".s3lite.sys", "usage.json", b"other");
    assert_eq!(storage.read_all(&ctx, ".s3lite.sys", "usage.json").await.unwrap(), b"other".to_vec(), "any other path below the system directory is read from the disk");

    // A drive that was never formatted has nothing cached; its missing format file is a missing file.
    let bare = drive("read-format-bare", false);
    let error = bare.storage.read_all(&ctx, ".s3lite.sys", "format.json").await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "{error:#}");
}

#[tokio::test]
async fn reading_a_slice_of_a_file_can_verify_the_whole_file_against_bitrot() {
    let drive = drive("read-file", true);
    let storage = drive.storage.clone();
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    storage.write_all(&ctx, "photos", "notes.txt", b"abcdefghij".to_vec()).await.unwrap();

    let mut hasher = SHA256.new();
    hasher.write_from(b"abcdefghij").unwrap();
    let mut verifier = BitrotVerifier { algorithm: SHA256, sum: hasher.sum(&[]) };
    let mut middle = [0u8; 4];
    let read = storage.read_file(&ctx, &StoragePath::new("photos", "notes.txt"), FileSlice { offset: 3, buf: &mut middle }, Some(&mut verifier)).await.unwrap();
    assert_eq!((read, &middle), (4, b"defg"), "the caller gets its slice while the whole file is hashed");

    let mut hasher = SHA256.new();
    hasher.write_from(b"abcdefghxy").unwrap();
    let mut wrong = BitrotVerifier { algorithm: SHA256, sum: hasher.sum(&[]) };
    let error = storage.read_file(&ctx, &StoragePath::new("photos", "notes.txt"), FileSlice { offset: 3, buf: &mut middle }, Some(&mut wrong)).await.unwrap_err();
    assert!(is(&error, StorageError::FileCorrupt), "a sum that does not match the bytes of the drive is bitrot: {error:#}");

    // The whole file has to be hashed, so the slice the caller asks for has to lie inside it: a slice
    // that runs past the end of the file cannot be read and cannot be verified.
    storage.write_all(&ctx, "photos", "short.txt", b"abcde".to_vec()).await.unwrap();
    let mut short = SHA256.new();
    short.write_from(b"abcde").unwrap();
    let mut short_verifier = BitrotVerifier { algorithm: SHA256, sum: short.sum(&[]) };
    let error = storage.read_file(&ctx, &StoragePath::new("photos", "short.txt"), FileSlice { offset: 3, buf: &mut middle }, Some(&mut short_verifier)).await.unwrap_err();
    assert!(s3lite_errkit::is_stream_end(&error), "the file ends before the slice the caller asked for: {error:#}");

    // A read of nothing is not an end of file.
    let mut nothing: [u8; 0] = [];
    assert_eq!(storage.read_file(&ctx, &StoragePath::new("photos", "notes.txt"), FileSlice { offset: 0, buf: &mut nothing }, None).await.unwrap(), 0);
}

#[tokio::test]
async fn reading_a_slice_refuses_a_path_the_drive_cannot_open() {
    let drive = drive("read-file-open", true);
    let storage = drive.storage.clone();
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();

    let mut head = [0u8; 4];
    let error = storage.read_file(&ctx, &StoragePath::new("photos", "gone.txt"), FileSlice { offset: 0, buf: &mut head }, None).await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "{error:#}");

    // A volume the drive does not hold is told before any file is opened.
    let error = storage.read_file(&ctx, &StoragePath::new("no-such-volume", "notes.txt"), FileSlice { offset: 0, buf: &mut head }, None).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // A volume name that can name no directory, and a name segment the file system cannot hold.
    let error = storage.read_file(&ctx, &StoragePath::new("..", "notes.txt"), FileSlice { offset: 0, buf: &mut head }, None).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");
    let error = storage.read_file(&ctx, &StoragePath::new("photos", &"z".repeat(256)), FileSlice { offset: 0, buf: &mut head }, None).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");
}

#[tokio::test]
async fn an_update_of_the_metadata_names_the_version_that_is_not_there() {
    let drive = drive("update-meta", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    let user = HashMap::from([("author".to_string(), "pavel".to_string())]);

    // An object with no metadata at all: the current version misses a file, a version named by its id misses a version.
    let error = disk.update_metadata(&ctx, StoragePath::new("photos", "none"), FileInfo { metadata: user.clone(), ..Default::default() }, UpdateMetadataOpts::default()).await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "an object without metadata has no current version to update: {error:#}");
    let error = disk.update_metadata(&ctx, StoragePath::new("photos", "none"), FileInfo { version_id: V1.to_string(), metadata: user.clone(), ..Default::default() }, UpdateMetadataOpts::default()).await.unwrap_err();
    assert!(is(&error, StorageError::FileVersionNotFound), "{error:#}");

    // A metadata file that is not an xl.meta of the format this drive writes cannot be updated either.
    put_file(&drive.directory, "photos", "junk/xl.meta", b"not an xl.meta at all");
    let error = disk.update_metadata(&ctx, StoragePath::new("photos", "junk"), FileInfo { version_id: V1.to_string(), metadata: user.clone(), ..Default::default() }, UpdateMetadataOpts::default()).await.unwrap_err();
    assert!(is(&error, StorageError::FileVersionNotFound), "a metadata file of another format holds no version of this drive: {error:#}");

    // A version that is there is updated; a caller that does not want the persistence of the drive gets a plain write.
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "obj"), inline_version("photos", "obj", V1, b"body")).await.unwrap();
    let updated = FileInfo { volume: "photos".to_string(), name: "obj".to_string(), version_id: V1.to_string(), metadata: user, ..Default::default() };
    disk.update_metadata(&ctx, StoragePath::new("photos", "obj"), updated, UpdateMetadataOpts { no_persistence: true, ..Default::default() }).await.unwrap();
    let read = read_one(&disk, &ctx, "photos", "obj", V1).await;
    assert_eq!(read.metadata.get("author").map(String::as_str), Some("pavel"), "an update without persistence still reaches the disk");
    assert_eq!((read.version_id.as_str(), read.size), (V1, 4), "the update changed the metadata of the version and nothing else");
}

#[tokio::test]
async fn the_first_metadata_of_an_object_is_written_on_its_own() {
    let drive = drive("fresh-meta", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    disk.make_vol(&ctx, "copies".to_string()).await.unwrap();

    // A fresh version writes its xl.meta without reading an old one: the object starts with exactly that version.
    let mut first = inline_version("photos", "first", V1, b"first");
    first.fresh = true;
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "first"), first).await.unwrap();
    let read = read_one(&disk, &ctx, "photos", "first", V1).await;
    assert_eq!((read.version_id.as_str(), read.size), (V1, 5), "the fresh version is the whole object: {read:?}");

    // The original volume of the request is checked when it is named: it has to be a volume of this drive.
    let mut with_orig = inline_version("photos", "orig", V1, b"orig");
    with_orig.fresh = true;
    disk.write_metadata(&ctx, "copies".to_string(), StoragePath::new("photos", "orig"), with_orig.clone()).await.unwrap();
    let error = disk.write_metadata(&ctx, "no-such-volume".to_string(), StoragePath::new("photos", "orig"), with_orig).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "a fresh write cannot name an original volume the drive does not hold: {error:#}");

    // The multipart volume of the deployment is written to stable storage: an upload that has started must survive.
    let upload_volume = drive.storage.sys.multipart().to_string();
    let mut upload = inline_version(&upload_volume, "up", V1, b"upload");
    upload.fresh = true;
    disk.write_metadata(&ctx, String::new(), StoragePath::new(&upload_volume, "up"), upload).await.unwrap();
    assert!(drive.directory.join(format!("{upload_volume}/up/xl.meta")).is_file(), "the metadata of an upload is written where the multipart engine reads it");
}

#[tokio::test]
async fn a_corrupted_metadata_of_the_current_format_starts_a_new_one() {
    let drive = drive("broken-meta", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    // An xl.meta with the header of this format and unreadable content is replaced, not repaired.
    put_file(&drive.directory, "photos", "broken/xl.meta", b"XL2 1   \0\0\0\0garbage");
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "broken"), inline_version("photos", "broken", V1, b"new")).await.unwrap();
    let read = read_one(&disk, &ctx, "photos", "broken", V1).await;
    assert_eq!((read.version_id.as_str(), read.size), (V1, 3), "a corrupted xl.meta starts a new one holding only the version that was written");

    // A metadata file of another format is not corrupted: it is simply no metadata, and the new object starts fresh.
    put_file(&drive.directory, "photos", "other/xl.meta", b"some other format entirely");
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "other"), inline_version("photos", "other", V2, b"second")).await.unwrap();
    let read = read_one(&disk, &ctx, "photos", "other", V2).await;
    assert_eq!((read.version_id.as_str(), read.size), (V2, 6), "an unreadable metadata file is replaced by the version being written");

    // A write of metadata that fails for a reason other than a missing object says why instead of starting a new one.
    let error = disk.write_metadata(&ctx, String::new(), StoragePath::new("..", "obj"), inline_version("..", "obj", V1, b"x")).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");
    let long = "x".repeat(256);
    let error = disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", &long), inline_version("photos", &long, V1, b"x")).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");
}

#[tokio::test]
async fn a_delete_of_a_version_that_cannot_read_its_metadata_says_why() {
    let drive = drive("delete-why", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    let plain = DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions::default() };

    // An empty xl.meta is the metadata of nothing: the current version misses a file, a named id misses a version.
    put_file(&drive.directory, "photos", "empty/xl.meta", b"");
    let error = disk.delete_version(&ctx, StoragePath::new("photos", "empty"), FileInfo::default(), DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions::default() }).await.unwrap_err();
    assert!(is(&error, StorageError::FileNotFound), "an empty metadata file is no version at all: {error:#}");
    let error = disk.delete_version(&ctx, StoragePath::new("photos", "empty"), FileInfo { version_id: V1.to_string(), ..Default::default() }, DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions::default() }).await.unwrap_err();
    assert!(is(&error, StorageError::FileVersionNotFound), "{error:#}");

    // A volume the drive does not hold: the read of the metadata fails for a reason that is not a missing file.
    let error = disk.delete_version(&ctx, StoragePath::new("no-such-volume", "obj"), FileInfo::default(), DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions::default() }).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // A name ending in a slash is a directory: the delete of the object runs, not the delete of a version.
    std::fs::create_dir_all(drive.directory.join("photos/an-empty-dir")).unwrap();
    disk.delete_version(&ctx, StoragePath::new("photos", "an-empty-dir/"), FileInfo::default(), plain).await.unwrap();
    assert!(!drive.directory.join("photos/an-empty-dir").exists(), "a version delete of a name ending in a slash removes the directory");
}

#[tokio::test]
async fn a_delete_of_one_version_keeps_the_metadata_for_the_other_versions() {
    let drive = drive("delete-two", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    let plain = DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions::default() };

    // Two versions of one object: one with its payload in a data directory, one inline.
    let kept = inline_version("photos", "obj", V1, b"kept");
    let moved = staged_version("photos", "obj", V2, DATA_DIR);
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "obj"), kept.clone()).await.unwrap();
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "obj"), moved.clone()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), format!("obj/{DATA_DIR}/part.1"), b"payload".to_vec()).await.unwrap();

    // The version with a payload on disk: its data directory goes, the xl.meta stays for the version left behind.
    disk.delete_version(&ctx, StoragePath::new("photos", "obj"), moved, DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions::default() }).await.unwrap();
    assert!(drive.directory.join("photos/obj/xl.meta").is_file(), "the metadata stays while another version is left");
    assert!(!drive.directory.join(format!("photos/obj/{DATA_DIR}")).exists(), "the data directory of the removed version is not left behind");
    let read = read_one(&disk, &ctx, "photos", "obj", V1).await;
    assert_eq!((read.version_id.as_str(), read.size), (V1, 4), "the version that was not asked for is still there");

    // The inline version names no data directory: removing it needs no trashing, and it is the last one.
    disk.delete_version(&ctx, StoragePath::new("photos", "obj"), kept, plain).await.unwrap();
    assert!(!drive.directory.join("photos/obj/xl.meta").exists(), "with no version left the object itself is removed");
}

#[tokio::test]
async fn the_metadata_backup_of_a_rename_that_is_undone_comes_back() {
    let drive = drive("undo-backup", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    // A rename that replaces an object keeps the metadata of the replaced version inside its own data directory.
    let replaced = staged_version("photos", "obj", "", DATA_DIR);
    disk.write_metadata(&ctx, "photos".to_string(), StoragePath::new("photos", "obj"), replaced).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), format!("obj/{DATA_DIR}/part.1"), b"data".to_vec()).await.unwrap();
    let fresh = inline_version("photos", "obj", "", b"fresh");
    disk.rename_data(&ctx, rename_within("photos", ".tmp/undo", "obj"), fresh, RenameOptions::default()).await.unwrap();
    assert!(drive.directory.join(format!("photos/obj/{DATA_DIR}/xl.meta.bkp")).is_file(), "the replaced version waits in its backup");

    // Undoing the write of that rename: the version that replaced the object is removed and the backup becomes xl.meta.
    let written = read_one(&disk, &ctx, "photos", "obj", "").await;
    let undo = DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions { undo_write: true, old_data_dir: DATA_DIR.to_string(), ..Default::default() } };
    disk.delete_version(&ctx, StoragePath::new("photos", "obj"), written, undo).await.unwrap();

    assert!(drive.directory.join("photos/obj/xl.meta").is_file(), "the undo puts a metadata file back");
    assert!(!drive.directory.join(format!("photos/obj/{DATA_DIR}/xl.meta.bkp")).exists(), "the backup is moved back, not copied");
    let read = read_one(&disk, &ctx, "photos", "obj", "").await;
    assert_eq!(read.data_dir, DATA_DIR, "the object that answers after the undo is the one that was replaced");
}

/// A body that breaks while it is read: the network of a PUT that dies in the middle of an upload.
struct BrokenReader;

impl std::io::Read for BrokenReader {
    fn read(&mut self, _buffer: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::from_raw_os_error(libc::EIO))
    }
}

#[tokio::test]
async fn a_drive_refuses_to_stream_a_file_it_cannot_open() {
    let drive = drive("stream-refuse", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), "notes.txt".to_string(), b"abcdefgh".to_vec()).await.unwrap();
    std::fs::create_dir(drive.directory.join("photos/adir")).unwrap();
    std::os::unix::fs::symlink("loop", drive.directory.join("photos/loop")).unwrap();

    // A volume that names nothing is answered before the path of the stream is joined.
    let error = disk.read_file_stream(&ctx, StoragePath::new("..", "notes.txt"), 0, 4).await.err().unwrap();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // A name no file system can hold is refused before the file is opened.
    let error = disk.read_file_stream(&ctx, StoragePath::new("photos", &"x".repeat(256)), 0, 4).await.err().unwrap();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");

    // The answers of an open that failed are told apart: a missing file below a volume that is there, a path that
    // cannot be walked because one of its parents is a file, and an error of the file system that is neither.
    let error = disk.read_file_stream(&ctx, StoragePath::new("photos", "gone.txt"), 0, 4).await.err().unwrap();
    assert!(is(&error, StorageError::FileNotFound), "{error:#}");
    let error = disk.read_file_stream(&ctx, StoragePath::new("photos", "notes.txt/inner"), 0, 4).await.err().unwrap();
    assert!(is(&error, StorageError::FileAccessDenied), "a parent that is a file refuses the access: {error:#}");
    let error = disk.read_file_stream(&ctx, StoragePath::new("photos", "loop"), 0, 4).await.err().unwrap();
    assert_eq!(
        s3lite_errkit::find::<_, std::io::Error>(&error).and_then(std::io::Error::raw_os_error),
        Some(libc::ELOOP),
        "a symbolic link pointing at itself is neither missing nor a wrong parent: {error:#}"
    );

    // A directory opens, but no range of it can be read: it is no regular file.
    let error = disk.read_file_stream(&ctx, StoragePath::new("photos", "adir"), 0, 4).await.err().unwrap();
    assert!(is(&error, StorageError::IsNotRegular), "{error:#}");

    // A range that starts where the file starts is streamed without seeking it at all.
    let mut stream = disk.read_file_stream(&ctx, StoragePath::new("photos", "notes.txt"), 0, 4).await.unwrap();
    let mut bytes = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut stream, &mut bytes).await.unwrap();
    assert_eq!(bytes, b"abcd", "a range from the start of the file streams its first bytes");
}

#[tokio::test]
async fn a_drive_that_keeps_direct_io_on_writes_a_big_file_in_aligned_blocks() {
    let drive = drive_odirect("odirect-write");
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    assert!(drive.storage.o_direct, "the drive probed direct I/O when it was opened");

    // A payload above the small block goes through the large aligned buffer of the pool and lands whole on disk.
    let payload: Vec<u8> = (0..70_000_usize).map(|index| (index % 251) as u8).collect();
    disk.write_all(&ctx, "photos".to_string(), "big.bin".to_string(), payload.clone()).await.unwrap();
    assert_eq!(disk.read_all(&ctx, "photos".to_string(), "big.bin".to_string()).await.unwrap(), payload, "an aligned write lands every byte");
    assert_eq!(std::fs::metadata(drive.directory.join("photos/big.bin")).unwrap().len(), 70_000, "the file on disk has the size that was written");

    // A CreateFile that announces no size never pays for direct I/O: it makes an empty file the ordinary way.
    let mut nothing: &[u8] = b"";
    drive.storage.create_file(&ctx, "", &StoragePath::new("photos", "zero.bin"), SyncFileSource { size: 0, reader: &mut nothing }).await.unwrap();
    assert_eq!(std::fs::metadata(drive.directory.join("photos/zero.bin")).unwrap().len(), 0, "an announced size of zero writes nothing");

    // A body that breaks in the middle of an aligned upload is answered by the error of the reader itself.
    let mut broken = BrokenReader;
    let error = drive.storage.create_file(&ctx, "", &StoragePath::new("photos", "cut.bin"), SyncFileSource { size: 10, reader: &mut broken }).await.unwrap_err();
    assert_eq!(
        s3lite_errkit::find::<_, std::io::Error>(&error).and_then(std::io::Error::raw_os_error),
        Some(libc::EIO),
        "the aligned copy reports the failure of the body: {error:#}"
    );
}

#[tokio::test]
async fn a_refused_create_file_leaves_no_directory_behind_in_the_temporary_volume() {
    let drive = drive("create-refuse", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    // A volume that names nothing is answered before the file of the new object is joined.
    let mut body: &[u8] = b"x";
    let error = disk.create_file(&ctx, String::new(), StoragePath::new("..", "late.txt"), FileSource { size: 1, reader: &mut body }).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // A name no file system can hold is refused before anything is opened.
    let mut body: &[u8] = b"x";
    let error = disk.create_file(&ctx, String::new(), StoragePath::new("photos", &"y".repeat(256)), FileSource { size: 1, reader: &mut body }).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");

    // A body shorter than the announced size is refused; when the volume is the temporary one, the directories the
    // refused write made are taken away with it.
    let mut short: &[u8] = b"abc";
    let error = disk.create_file(&ctx, String::new(), StoragePath::new(".s3lite.sys/tmp", "upload/deep.txt"), FileSource { size: 10, reader: &mut short }).await.unwrap_err();
    assert!(is(&error, StorageError::LessData), "{error:#}");
    assert!(!drive.directory.join(".s3lite.sys/tmp/upload").exists(), "the directory the refused upload made is gone");

    // A reader that breaks in the middle of an upload is answered by the error of the reader itself.
    let mut broken = BrokenReader;
    let error = drive.storage.create_file(&ctx, "", &StoragePath::new("photos", "broken.txt"), SyncFileSource { size: 10, reader: &mut broken }).await.unwrap_err();
    assert_eq!(
        s3lite_errkit::find::<_, std::io::Error>(&error).and_then(std::io::Error::raw_os_error),
        Some(libc::EIO),
        "the failure of the body passes through: {error:#}"
    );
}

#[tokio::test]
async fn the_staged_metadata_of_a_refused_write_is_removed_from_the_temporary_volume() {
    let drive = drive("meta-stage", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), "notes.txt".to_string(), b"not a directory".to_vec()).await.unwrap();

    let staged = drive.directory.join(".s3lite.sys/tmp");
    let left = |staged: &std::path::Path| std::fs::read_dir(staged).map(|entries| entries.count()).unwrap_or(0);

    // A volume that names nothing is answered before the metadata is staged.
    let error = drive.storage.write_all_meta(&ctx, "..", "obj/xl.meta", WriteSpec { data: b"meta", sync: true, skip_parent: "" }).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // A name no file system can hold is answered before the temporary file is made.
    let error = drive.storage.write_all_meta(&ctx, "photos", &"z".repeat(256), WriteSpec { data: b"meta", sync: true, skip_parent: "" }).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");

    // The staged file is written, but it cannot be linked below a file: the staged file is removed again.
    let before = left(&staged);
    let error = drive.storage.write_all_meta(&ctx, "photos", "notes.txt/inner/xl.meta", WriteSpec { data: b"meta", sync: true, skip_parent: "" }).await.unwrap_err();
    assert!(is(&error, StorageError::FileAccessDenied), "a parent that is a file refuses the link: {error:#}");
    assert_eq!(left(&staged), before, "nothing of the refused write is left in the temporary volume");
}

#[tokio::test]
async fn a_whole_file_write_is_refused_for_a_call_that_is_over_and_for_a_volume_that_names_nothing() {
    let drive = drive("whole-write", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    let canceled = Ctx::background().child();
    canceled.cancel();
    let error = drive.storage.write_whole_file(&canceled, "photos", "one.txt", WriteSpec { data: b"a", sync: false, skip_parent: "" }).await.unwrap_err();
    assert!(error.to_string().contains("canceled"), "a call that is over writes nothing: {error:#}");

    let error = drive.storage.write_whole_file(&ctx, "..", "one.txt", WriteSpec { data: b"a", sync: false, skip_parent: "" }).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // A volume that names nothing is answered the same way by the public write of a whole file.
    let error = disk.write_all(&ctx, "..".to_string(), "one.txt".to_string(), b"a".to_vec()).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    // A whole-file write that asks for no sync is refused the same way when a parent of the name is a file.
    disk.write_all(&ctx, "photos".to_string(), "notes.txt".to_string(), b"first".to_vec()).await.unwrap();
    let error = drive.storage.write_whole_file(&ctx, "photos", "notes.txt/inner", WriteSpec { data: b"a", sync: false, skip_parent: "" }).await.unwrap_err();
    assert!(is(&error, StorageError::FileAccessDenied), "a parent that is a file cannot hold the file: {error:#}");

    // A drive whose temporary volume directory is gone cannot stage metadata at all: the write of the staged file
    // names the missing directory and nothing is left behind.
    std::fs::remove_dir_all(drive.directory.join(".s3lite.sys/tmp")).unwrap();
    let error = drive.storage.write_all_meta(&ctx, "photos", "obj/xl.meta", WriteSpec { data: b"meta", sync: true, skip_parent: "" }).await.unwrap_err();
    assert_eq!(
        s3lite_errkit::find::<_, std::io::Error>(&error).and_then(std::io::Error::raw_os_error),
        Some(libc::ENOENT),
        "the staging of the metadata names the missing temporary directory: {error:#}"
    );
}

#[tokio::test]
async fn the_first_metadata_of_an_upload_is_written_with_the_drive_as_its_topmost_parent() {
    let drive = drive("fresh-multipart", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();

    // The first metadata of an upload names no parent to skip, so the drive itself is the topmost directory the write
    // may create in. The metadata is bigger than the direct-I/O size, so the write goes through the direct-write path
    // of the drive, which here copies the ordinary way because this host keeps direct I/O off.
    let mut version = inline_version(".s3lite.sys/multipart", "upload/obj", V1, b"hello");
    version.metadata = (0..40).map(|index| (format!("key-{index}"), "v".repeat(200))).collect();
    version.fresh = true;
    disk.write_metadata(&ctx, String::new(), StoragePath::new(".s3lite.sys/multipart", "upload/obj"), version).await.unwrap();

    let on_disk = std::fs::read(drive.directory.join(".s3lite.sys/multipart/upload/obj/xl.meta")).unwrap();
    assert!(on_disk.len() > 4096, "the metadata of the upload is big enough for the aligned write: {}", on_disk.len());
    let read = disk.read_xl(&ctx, ".s3lite.sys/multipart".to_string(), "upload/obj".to_string(), true).await.unwrap();
    assert_eq!(read.buf.unwrap(), on_disk, "the upload of the multipart volume reads back byte for byte, inline payload included");
    let stripped = disk.read_xl(&ctx, ".s3lite.sys/multipart".to_string(), "upload/obj".to_string(), false).await.unwrap();
    assert!(stripped.buf.unwrap().len() < on_disk.len(), "the same read without the payload answers the metadata alone");
}

#[tokio::test]
async fn a_drive_that_writes_its_own_format_remembers_it_without_reading_the_disk_again() {
    let drive = drive("format-cache", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    let rewritten = br#"{"version":"1","format":"xl","id":"d","xl":{"version":"3","this":"disk-a","sets":[["disk-a"]],"distributionAlgo":"CRCMOD"}}"#;

    disk.write_all(&ctx, ".s3lite.sys".to_string(), "format.json".to_string(), rewritten.to_vec()).await.unwrap();

    assert_eq!(drive.storage.r_lock().format_data, rewritten.to_vec(), "the drive keeps the format it was given");
    assert_eq!(disk.read_all(&ctx, ".s3lite.sys".to_string(), "format.json".to_string()).await.unwrap(), rewritten.to_vec(), "a read of the format answers what the drive remembers");
    assert_eq!(std::fs::read(drive.directory.join(".s3lite.sys/format.json")).unwrap(), rewritten.to_vec(), "and the file on disk holds it as well");

    // Another file of the system bucket is no format: it is written like any other file and changes nothing cached.
    let policy = br#"{"Version":"2012-10-17"}"#;
    disk.write_all(&ctx, ".s3lite.sys".to_string(), "buckets/photos/policy.json".to_string(), policy.to_vec()).await.unwrap();
    assert_eq!(std::fs::read(drive.directory.join(".s3lite.sys/buckets/photos/policy.json")).unwrap(), policy.to_vec(), "the file of the system bucket lands where it was named");
    assert_eq!(drive.storage.r_lock().format_data, rewritten.to_vec(), "a write below the system bucket is never taken for the format of the drive");
}

#[tokio::test]
async fn a_refused_append_names_the_volume_the_name_or_the_parent_that_is_in_the_way() {
    let drive = drive("append-refuse", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), "notes.txt".to_string(), b"first".to_vec()).await.unwrap();

    let error = disk.append_file(&ctx, "..".to_string(), "notes.txt".to_string(), b"x".to_vec()).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    let error = disk.append_file(&ctx, "photos".to_string(), "x".repeat(256), b"x".to_vec()).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");

    let error = disk.append_file(&ctx, "photos".to_string(), "notes.txt/inner".to_string(), b"x".to_vec()).await.unwrap_err();
    assert!(is(&error, StorageError::FileAccessDenied), "a parent that is a file cannot hold the appended file: {error:#}");
    assert_eq!(disk.read_all(&ctx, "photos".to_string(), "notes.txt".to_string()).await.unwrap(), b"first".to_vec(), "the file that was in the way kept its content");

    // A volume that was made and whose directory was then removed: the append asks the file system about the volume
    // before it opens anything, and the answer is that the volume is gone.
    disk.make_vol(&ctx, "gone".to_string()).await.unwrap();
    std::fs::remove_dir_all(drive.directory.join("gone")).unwrap();
    let error = disk.append_file(&ctx, "gone".to_string(), "notes.txt".to_string(), b"x".to_vec()).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "an append to a volume whose directory is gone names the volume: {error:#}");
}

#[tokio::test]
async fn a_drive_of_a_set_of_sd_cards_writes_big_files_without_direct_io_although_the_deployment_keeps_it_on() {
    let drive = drive_sd("sd-write");
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    assert!(drive.host.odirect_enabled(), "the deployment keeps direct I/O on");
    assert!(!drive.storage.o_direct, "a drive of a set of SD cards refuses direct I/O for itself");

    // The same payload size as the direct-I/O drive: above the small block, so it takes the large buffer of the pool,
    // but it is copied the ordinary way because the drive does not do aligned writes.
    let payload: Vec<u8> = (0..70_000_usize).map(|index| (index % 251) as u8).collect();
    disk.write_all(&ctx, "photos".to_string(), "big.bin".to_string(), payload.clone()).await.unwrap();
    assert_eq!(disk.read_all(&ctx, "photos".to_string(), "big.bin".to_string()).await.unwrap(), payload, "an ordinary copy of a big payload lands every byte");
    assert_eq!(std::fs::metadata(drive.directory.join("photos/big.bin")).unwrap().len(), 70_000, "the file on disk has the size that was written");
}

#[tokio::test]
async fn a_part_that_is_a_directory_or_shorter_than_announced_is_reported_as_it_is() {
    let drive = drive("part-check", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    let version = inline_version("photos", "obj", V1, b"hello");
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "obj"), version.clone()).await.unwrap();
    let mut on_disk = version.clone();
    on_disk.data = None;
    on_disk.data_dir = DATA_DIR.to_string();
    on_disk.parts[0].size = 4096;

    // A part name that is a directory is no part at all: the shard of a part is a file.
    std::fs::create_dir_all(drive.directory.join(format!("photos/obj/{DATA_DIR}/part.1"))).unwrap();
    assert_eq!(disk.check_parts(&ctx, "photos".to_string(), "obj".to_string(), on_disk.clone()).await.unwrap().results, vec![CHECK_PART_FILE_NOT_FOUND]);

    // A shard that is shorter than the metadata announces is a corrupt part.
    std::fs::remove_dir(drive.directory.join(format!("photos/obj/{DATA_DIR}/part.1"))).unwrap();
    std::fs::write(drive.directory.join(format!("photos/obj/{DATA_DIR}/part.1")), vec![b'x'; 10]).unwrap();
    assert_eq!(disk.check_parts(&ctx, "photos".to_string(), "obj".to_string(), on_disk.clone()).await.unwrap().results, vec![CHECK_PART_FILE_CORRUPT]);
}#[tokio::test]
async fn a_part_check_of_a_volume_that_is_gone_names_the_volume_and_not_the_file() {
    let drive = drive("parts-gone", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "gone".to_string()).await.unwrap();

    let version = inline_version("gone", "obj", V1, b"hello");
    disk.write_metadata(&ctx, String::new(), StoragePath::new("gone", "obj"), version.clone()).await.unwrap();
    let mut on_disk = version;
    on_disk.data = None;
    on_disk.data_dir = DATA_DIR.to_string();

    // The directory of the volume is taken away while the drive stays open: every part of the object is gone
    // with it, and the answer names the volume instead of reporting a missing file.
    std::fs::remove_dir_all(drive.directory.join("gone")).unwrap();
    assert_eq!(disk.check_parts(&ctx, "gone".to_string(), "obj".to_string(), on_disk.clone()).await.unwrap().results, vec![CHECK_PART_VOLUME_NOT_FOUND]);

    // A volume the drive never held answers the same way.
    assert_eq!(disk.check_parts(&ctx, "never".to_string(), "obj".to_string(), on_disk).await.unwrap().results, vec![CHECK_PART_VOLUME_NOT_FOUND]);
}

#[tokio::test]
async fn a_part_check_below_the_system_directory_skips_the_access_check_of_the_volume() {
    let drive = drive("parts-meta", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();

    // Nothing below the system directory is ever a missing volume: the drive never stats the directory of such a
    // volume, so a staged upload that is not there answers a missing part and nothing else.
    let staged = inline_version(".s3lite.sys", "multipart/upload/obj", V1, b"hello");
    let mut on_disk = staged;
    on_disk.data = None;
    on_disk.data_dir = DATA_DIR.to_string();
    let checked = disk.check_parts(&ctx, ".s3lite.sys".to_string(), "multipart/upload/obj".to_string(), on_disk).await.unwrap();
    assert_eq!(checked.results, vec![CHECK_PART_FILE_NOT_FOUND]);
}

#[tokio::test]
async fn a_part_that_cannot_be_stat_ed_for_a_reason_other_than_missing_is_answered_as_it_is() {
    let drive = drive("part-stat", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    let version = inline_version("photos", "obj", V1, b"hello");
    disk.write_metadata(&ctx, String::new(), StoragePath::new("photos", "obj"), version.clone()).await.unwrap();
    let mut on_disk = version;
    on_disk.data = None;
    on_disk.data_dir = DATA_DIR.to_string();

    // A parent that is a file cannot be walked into: the part is missing, the volume is not.
    std::fs::write(drive.directory.join(format!("photos/obj/{DATA_DIR}")), b"x").unwrap();
    assert_eq!(disk.check_parts(&ctx, "photos".to_string(), "obj".to_string(), on_disk.clone()).await.unwrap().results, vec![CHECK_PART_FILE_NOT_FOUND]);

    // A symbolic link that names itself is neither a missing file nor a wrong parent: the drive has no mapping
    // for the answer of the file system and reports the part as unknown.
    std::fs::remove_file(drive.directory.join(format!("photos/obj/{DATA_DIR}"))).unwrap();
    std::os::unix::fs::symlink(DATA_DIR, drive.directory.join(format!("photos/obj/{DATA_DIR}"))).unwrap();
    assert_eq!(disk.check_parts(&ctx, "photos".to_string(), "obj".to_string(), on_disk).await.unwrap().results, vec![CHECK_PART_UNKNOWN]);
}

#[tokio::test]
async fn a_part_check_refuses_a_volume_that_names_nothing_and_a_name_no_file_system_can_hold() {
    let drive = drive("parts-names", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    let version = inline_version("photos", "obj", V1, b"hello");
    let mut on_disk = version;
    on_disk.data = None;
    on_disk.data_dir = DATA_DIR.to_string();

    let error = disk.check_parts(&ctx, "".to_string(), "obj".to_string(), on_disk.clone()).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "a volume that names nothing names no directory: {error:#}");
    let error = disk.check_parts(&ctx, "photos".to_string(), "x".repeat(256), on_disk).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "a name longer than any file system is refused before a part is stat'ed: {error:#}");
}

#[tokio::test]
async fn a_delete_names_the_volume_that_is_gone_and_the_name_that_is_too_long() {
    let drive = drive("delete-names", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();

    let error = disk.delete(&ctx, "".to_string(), "obj".to_string(), DeleteOptions::default()).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");

    disk.make_vol(&ctx, "gone".to_string()).await.unwrap();
    std::fs::remove_dir_all(drive.directory.join("gone")).unwrap();
    let error = disk.delete(&ctx, "gone".to_string(), "obj".to_string(), DeleteOptions::default()).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "the access check of the volume answers before the path is joined: {error:#}");

    let error = disk.delete(&ctx, "photos".to_string(), "x".repeat(256), DeleteOptions::default()).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");
}

#[tokio::test]
async fn a_bulk_delete_stops_at_the_first_path_it_cannot_move_to_the_trash() {
    let drive = drive("bulk-stop", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), "m/one".to_string(), b"1".to_vec()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), "m/two".to_string(), b"2".to_vec()).await.unwrap();

    let error = disk.delete_bulk(&ctx, "".to_string(), vec!["m/one".to_string()]).await.unwrap_err();
    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");
    let error = disk.delete_bulk(&ctx, "photos".to_string(), vec!["x".repeat(256)]).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");

    // A path another node has already taken away is the answer of the bulk delete: the paths before it are
    // already in the trash and the ones after it are never touched.
    let paths = vec!["m/one".to_string(), "m/gone".to_string(), "m/two".to_string()];
    let error = disk.delete_bulk(&ctx, "photos".to_string(), paths).await.unwrap_err();
    assert_eq!(s3lite_errkit::find::<_, std::io::Error>(&error).and_then(std::io::Error::raw_os_error), Some(libc::ENOENT), "the rename into the trash keeps the answer of the file system: {error:#}");
    assert!(!drive.directory.join("photos/m/one").exists(), "the path before the failure was moved to the trash");
    assert!(drive.directory.join("photos/m/two").exists(), "the path after the failure stays where it is");
}

#[tokio::test]
async fn a_delete_never_leaves_the_volume_it_was_given() {
    let drive = drive("delete-escape", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let ctx = Ctx::background();
    disk.make_vol(&ctx, "photos".to_string()).await.unwrap();
    disk.write_all(&ctx, "photos".to_string(), "a/b/c.txt".to_string(), b"x".to_vec()).await.unwrap();
    std::fs::write(drive.directory.join("outside.txt"), b"keep").unwrap();

    // An object name that walks out of the volume is refused: the delete stops at the base of the volume and
    // nothing else below the drive root is touched.
    disk.delete(&ctx, "photos".to_string(), "../outside.txt".to_string(), DeleteOptions::default()).await.unwrap();
    assert_eq!(std::fs::read(drive.directory.join("outside.txt")).unwrap(), b"keep", "a name walking up deletes nothing outside the volume");
    assert!(drive.directory.join("photos/a/b/c.txt").exists(), "the object of the refused delete stays where it is");

    // The volume itself is the base of the delete: the empty name names the base, and the base is never removed.
    disk.delete(&ctx, "photos".to_string(), "".to_string(), DeleteOptions::default()).await.unwrap();
    assert!(drive.directory.join("photos").exists(), "a delete never removes the volume it was given");
}

// --- The disk ID gate: what a call must name, and what a drive that cannot say answers ---------------------------

#[tokio::test]
async fn a_call_that_names_the_id_of_the_drive_is_admitted_when_the_drive_reports_it() {
    let formatted = drive("check-id", true);
    let disk = formatted.disk.clone();

    // The ID format.json holds is exactly the ID a call may name; an empty name asks for no check at all.
    disk.check_id(DISK_ID).unwrap();
    disk.check_id("").unwrap();

    // A drive that reports no ID of its own answers that error, which is not a mismatch of IDs.
    let unformatted = drive("check-id-unformatted", false);
    let error = unformatted.disk.check_id(DISK_ID).unwrap_err();
    assert!(is(&error, StorageError::UnformattedDisk), "{error:#}");
}

#[tokio::test]
async fn a_drive_that_stopped_reporting_an_id_is_stale_and_answers_the_error_of_reading_it() {
    let drive = drive("stale-id", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);

    // The format file of the drive is gone while an ID is remembered: the wrapper cannot compare anything, so the
    // error of reading format.json is the answer of the call rather than DiskNotFound.
    std::fs::remove_file(drive.directory.join(".s3lite.sys/format.json")).unwrap();
    {
        let mut state = drive.storage.lock_exclusive();
        state.format_last_check = s3lite_time::Timestamp::default();
    }
    let error = disk.check_disk_stale().unwrap_err();
    assert!(is(&error, StorageError::UnformattedDisk), "{error:#}");
    assert!(!disk.is_online(), "a drive that reports nothing is not the drive that was remembered");
}

#[tokio::test]
async fn the_disk_info_of_a_drive_whose_directory_is_gone_is_the_error_of_the_drive() {
    let drive = drive("disk-info-gone", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);

    // The directory of the drive was taken away from under the server: DiskInfo answers the error of the drive and
    // leaves the caller's struct untouched instead of reporting zeroes for a disk that is not there.
    std::fs::remove_dir_all(&drive.directory).unwrap();
    let mut info = DiskInfo::default();
    let error = disk.disk_info_outcome(&Ctx::background(), DiskInfoOptions::default(), &mut info).await.unwrap_err();
    assert!(is(&error, StorageError::DiskNotFound), "{error:#}");
    assert_eq!(info.id, "", "a DiskInfo that failed sets nothing");
}

#[tokio::test]
async fn the_scanner_of_a_local_drive_throttles_as_the_host_of_the_drive_asked() {
    let drive = drive("scanner", true);
    let disk = drive.disk.clone();
    disk.set_disk_id(DISK_ID);
    let (updates, mut received) = tokio::sync::mpsc::channel(1);
    let mut cache = s3lite_types::reloc::usage_cache::DataUsageCache::default();
    cache.info.name = "photos".to_string();

    let scanned = disk
        .ns_scanner(
            &Ctx::background(),
            cache,
            NSScannerOpts { updates: Some(updates), scan_mode: crate::admin_types::HEAL_NORMAL_SCAN, should_sleep: Box::new(|| false) },
        )
        .await
        .unwrap();

    assert_eq!(scanned.info.name, format!("photos:{}", crate::admin_types::HEAL_NORMAL_SCAN), "the scan ran on the drive whose ID is remembered");
    assert!(drive.host.hooks.scanner_slept.load(Ordering::SeqCst), "the scan is asked to throttle as the host of the drive answers, not as the caller of the scan asked");
    assert!(received.recv().await.is_none(), "the scan closed the channel it was handed for the entries it found");
}
