use crate::prelude::{Error, Result, SysDirs};
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::{
    DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StoragePath, VersionLoc,
};
use s3lite_time::Timestamp;
use s3lite_types::reloc::xl_consts::ReadOptions;
use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite};
use tokio::sync::Notify;

pub(crate) struct MetadataDrive {
    raw: Mutex<HashMap<(String, String), Vec<u8>>>,
    files: Mutex<HashMap<(String, String), Vec<u8>>>,
    next_read: Mutex<Option<Arc<Notify>>>,
    missing: StorageError,
    fail_write: AtomicBool,
    fail_update: AtomicBool,
    fail_read: AtomicBool,
    fail_shard: AtomicBool,
    closes: AtomicUsize,
    endpoint: Option<Endpoint>,
    probe: Option<std::result::Result<DiskInfo, StorageError>>,
    healing: Option<HealingTracker>,
    metrics_requests: Mutex<Vec<bool>>,
    scan_results: Mutex<HashMap<String, std::result::Result<DataUsageEntry, StorageError>>>,
    scanned: Mutex<Vec<(String, u32, bool)>>,
    directories: Mutex<Option<HashSet<String>>>,
    cleanup_calls: Mutex<Vec<(String, String)>>,
    renamed: Mutex<Vec<FileInfo>>,
    list_entries: Mutex<Option<Vec<String>>>,
    make_vol_failure: Mutex<Option<StorageError>>,
    list_failure: Mutex<Option<StorageError>>,
    rename_failure: Mutex<Option<StorageError>>,
    delete_failure: Mutex<Option<StorageError>>,
    replaced_data_dir: Mutex<Option<String>>,
    update_failure: Mutex<Option<Box<dyn Fn() -> Error + Send + Sync>>>,
    update_attempts: AtomicUsize,
    write_failure: Mutex<Option<StorageError>>,
    write_attempts: AtomicUsize,
    scan_cancels: AtomicBool,
    first_scan_paused: AtomicBool,
    crash_stream: AtomicBool,
}

impl MetadataDrive {
    pub(crate) fn new(outcome: std::result::Result<Vec<u8>, StorageError>) -> Self {
        let mut raw = HashMap::new();
        let missing = match outcome {
            Ok(bytes) => {
                raw.insert(("reports".into(), "report.csv".into()), bytes);
                StorageError::FileNotFound
            }
            Err(error) => error,
        };
        Self {
            raw: Mutex::new(raw),
            files: Mutex::new(HashMap::new()),
            next_read: Mutex::new(None),
            missing,
            fail_write: AtomicBool::new(false),
            fail_update: AtomicBool::new(false),
            fail_read: AtomicBool::new(false),
            fail_shard: AtomicBool::new(false),
            closes: AtomicUsize::new(0),
            endpoint: None,
            probe: None,
            healing: None,
            metrics_requests: Mutex::new(Vec::new()),
            scan_results: Mutex::new(HashMap::new()),
            scanned: Mutex::new(Vec::new()),
            directories: Mutex::new(None),
            cleanup_calls: Mutex::new(Vec::new()),
            renamed: Mutex::new(Vec::new()),
            list_entries: Mutex::new(None),
            make_vol_failure: Mutex::new(None),
            list_failure: Mutex::new(None),
            rename_failure: Mutex::new(None),
            delete_failure: Mutex::new(None),
            replaced_data_dir: Mutex::new(None),
            update_failure: Mutex::new(None),
            update_attempts: AtomicUsize::new(0),
            write_failure: Mutex::new(None),
            write_attempts: AtomicUsize::new(0),
            scan_cancels: AtomicBool::new(false),
            first_scan_paused: AtomicBool::new(false),
            crash_stream: AtomicBool::new(false),
        }
    }

    pub(super) fn with_endpoint(mut self, endpoint: Endpoint) -> Self {
        self.endpoint = Some(endpoint);
        self
    }

    pub(crate) fn with_probe(mut self, probe: std::result::Result<DiskInfo, StorageError>) -> Self {
        self.probe = Some(probe);
        self
    }

    pub(crate) fn with_healing(mut self, tracker: HealingTracker) -> Self {
        self.healing = Some(tracker);
        self
    }

    pub(super) fn metrics_requests(&self) -> Vec<bool> {
        self.metrics_requests.lock().unwrap().clone()
    }

    pub(super) fn report_usage(&self, bucket: &str, result: std::result::Result<DataUsageEntry, StorageError>) {
        self.scan_results.lock().unwrap().insert(bucket.into(), result);
    }

    /// Arms the double so that the next namespace scan cancels the context of the scan and stops.
    pub(super) fn cancel_context_on_scan(&self) {
        self.scan_cancels.store(true, Ordering::Relaxed);
    }

    /// The first namespace scan of this drive pauses. The saver of the set parks inside its own
    /// publish while the drive is quiet, so it no longer drains the reports of the scan.
    pub(crate) fn pause_first_scan(&self) {
        self.first_scan_paused.store(true, Ordering::Relaxed);
    }

    pub(super) fn scanned(&self) -> Vec<(String, u32, bool)> {
        self.scanned.lock().unwrap().clone()
    }

    /// The next directory listing of this drive answers with this reason.
    pub(crate) fn list_fails_with(&self, error: StorageError) {
        *self.list_failure.lock().unwrap() = Some(error);
    }

    /// The next request to create a directory on this drive fails with this reason.
    pub(crate) fn fail_next_make_vol(&self, error: StorageError) {
        *self.make_vol_failure.lock().unwrap() = Some(error);
    }

    /// Every rename of data onto this drive answers with this reason.
    pub(crate) fn refuse_renames(&self, reason: StorageError) {
        *self.rename_failure.lock().unwrap() = Some(reason);
    }

    /// The data directory of the revision this drive replaces, as `rename_data` reports it.
    pub(crate) fn reports_replaced_data_dir(&self, data_dir: &str) {
        *self.replaced_data_dir.lock().unwrap() = Some(data_dir.to_string());
    }

    /// This drive refuses to remove the data directory of the revision a put replaces.
    pub(crate) fn refuse_replaced_data_dir_removal(&self, reason: StorageError) {
        *self.delete_failure.lock().unwrap() = Some(reason);
    }

    /// Every directory listing of this drive answers with exactly these entries.
    pub(crate) fn list_returns(&self, entries: &[&str]) {
        *self.list_entries.lock().unwrap() = Some(entries.iter().map(|name| (*name).to_string()).collect());
    }

    pub(super) fn set_directories(&self, names: &[&str]) {
        *self.directories.lock().unwrap() = Some(names.iter().map(|name| (*name).to_string()).collect());
    }

    pub(super) fn contains_directory(&self, name: &str) -> bool {
        self.directories.lock().unwrap().as_ref().unwrap().contains(name)
    }

    pub(super) fn cleanup_calls(&self) -> Vec<(String, String)> {
        self.cleanup_calls.lock().unwrap().clone()
    }

    pub(super) fn lose_object(&self, bucket: &str, object: &str) {
        assert!(
            self.raw
                .lock()
                .unwrap()
                .remove(&(bucket.into(), object.into()))
                .is_some()
        );
    }

    pub(crate) fn fail_next_write(&self) {
        self.fail_write.store(true, Ordering::Relaxed);
    }

    pub(super) fn fail_next_metadata_update(&self) {
        self.fail_update.store(true, Ordering::Relaxed);
    }

    /// Every metadata update of this drive answers with this reason.
    pub(crate) fn refuse_metadata_updates(&self, reason: StorageError) {
        *self.update_failure.lock().unwrap() = Some(Box::new(move || reason.into()));
    }

    /// Every metadata update of this drive answers with a fresh answer built by this factory.
    pub(crate) fn refuse_metadata_updates_with(&self, reason: impl Fn() -> Error + Send + Sync + 'static) {
        *self.update_failure.lock().unwrap() = Some(Box::new(reason));
    }

    /// Every metadata write of this drive answers with this reason.
    pub(crate) fn refuse_writes(&self, reason: StorageError) {
        *self.write_failure.lock().unwrap() = Some(reason);
    }

    // What this drive answers a rename of a staged version: the directory of the revision it replaced.
    fn rename_response(&self) -> RenameDataResp {
        RenameDataResp {
            old_data_dir: self.replaced_data_dir.lock().unwrap().clone().unwrap_or_default(),
            ..Default::default()
        }
    }

    /// How many times this drive was asked to write the metadata of an object.
    pub(crate) fn write_attempts(&self) -> usize {
        self.write_attempts.load(Ordering::Relaxed)
    }

    /// How many times this drive was asked to update the metadata of an object.
    pub(crate) fn update_attempts(&self) -> usize {
        self.update_attempts.load(Ordering::Relaxed)
    }

    pub(super) fn fail_next_metadata_read(&self) {
        self.fail_read.store(true, Ordering::Relaxed);
    }

    pub(super) fn fail_next_shard_write(&self) {
        self.fail_shard.store(true, Ordering::Relaxed);
    }

    /// Every streamed shard read of this drive crashes the reading task instead of answering.
    pub(crate) fn crash_stream_reads(&self) {
        self.crash_stream.store(true, Ordering::Relaxed);
    }

    pub(super) fn close_count(&self) -> usize {
        self.closes.load(Ordering::Relaxed)
    }

    pub(super) fn pause_next_read(&self) -> Arc<Notify> {
        let ready = Arc::new(Notify::new());
        let previous = self.next_read.lock().unwrap().replace(ready.clone());
        assert!(previous.is_none());
        ready
    }

    pub(super) fn corrupt_part(&self, bucket: &str, object: &str) {
        let prefix = format!("{object}/");
        let mut files = self.files.lock().unwrap();
        let (_, bytes) = files
            .iter_mut()
            .find(|((volume, path), _)| volume == bucket && path.starts_with(&prefix))
            .expect("committed shard");
        bytes[0] ^= 0xff;
    }

    pub(super) fn corrupt_inline_shard(&self, path: StoragePath) {
        self.change_metadata(path, false, |metadata| {
            let mut shard = metadata.data.find(NULL_VERSION_ID).expect("inline cache shard").to_vec();
            shard[0] ^= 0xff;
            metadata.data.replace(NULL_VERSION_ID, &shard);
            Ok(())
        }).unwrap();
    }

    /// Replaces the file info one drive stored for an object, keeping its inline data: the way a
    /// peer or a damaged drive leaves a version whose erasure layout no coder can be built from.
    pub(crate) fn rewrite_stored_file_info(
        &self,
        path: StoragePath,
        change: impl FnOnce(&mut FileInfo),
    ) -> Result<()> {
        let key = (path.volume.clone(), path.path.clone());
        let Some(stored) = self.raw.lock().unwrap().get(&key).cloned() else {
            return Err(self.missing.clone().into());
        };
        let null_version = String::new();
        let mut info = get_file_info(&stored, &key.0, &key.1, &null_version, FileInfoOpts { data: true, ..Default::default() })?;
        change(&mut info);
        self.change_metadata(path, false, |metadata| metadata.add_version(info))
    }

    pub(super) fn staged_file_count(&self) -> usize {
        let sys = SysDirs::standard();
        self.files.lock().unwrap().keys().filter(|(volume, _)| volume == sys.tmp()).count()
    }

    pub(crate) fn renamed_infos(&self) -> Vec<FileInfo> {
        self.renamed.lock().unwrap().clone()
    }

    fn change_metadata(
        &self,
        path: StoragePath,
        create: bool,
        change: impl FnOnce(&mut XlMetaV2) -> Result<()>,
    ) -> Result<()> {
        self.write_attempts.fetch_add(1, Ordering::Relaxed);
        if let Some(reason) = self.write_failure.lock().unwrap().clone() {
            return Err(reason.into());
        }
        if self.fail_write.swap(false, Ordering::Relaxed) {
            return Err(StorageError::FaultyDisk.into());
        }
        let mut raw = self.raw.lock().unwrap();
        let mut metadata = XlMetaV2::default();
        let key = (path.volume, path.path);
        match raw.get(&key) {
            Some(bytes) => metadata.load_or_convert(bytes)?,
            None if create && self.missing == StorageError::FileNotFound => {}
            None => return Err(self.missing.clone().into()),
        }
        change(&mut metadata)?;
        raw.insert(key, metadata.append_to(Vec::new())?);
        Ok(())
    }
}

#[async_trait::async_trait]
impl StorageAPI for MetadataDrive {
    fn string(&self) -> String {
        "restore metadata drive".into()
    }
    fn is_online(&self) -> bool {
        true
    }
    fn last_conn(&self) -> Timestamp {
        Timestamp::default()
    }
    fn is_local(&self) -> bool {
        true
    }
    fn hostname(&self) -> String {
        String::new()
    }
    fn endpoint(&self) -> Endpoint {
        self.endpoint.clone().expect("drive endpoint was not configured")
    }
    fn close(&self) -> Result<()> {
        self.closes.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    fn get_disk_id(&self) -> Result<String> {
        panic!("unexpected drive identifier lookup")
    }
    fn set_disk_id(&self, _: &str) {
        panic!("unexpected drive identifier write")
    }
    fn healing(&self) -> Option<HealingTracker> {
        assert!(self.probe.is_some(), "unexpected healing inspection");
        self.healing.clone()
    }
    fn get_disk_loc(&self) -> (isize, isize, isize) {
        panic!("unexpected drive location lookup")
    }

    async fn read_xl(&self, _: &Ctx, volume: String, path: String, _: bool) -> Result<RawFileInfo> {
        if self.fail_read.swap(false, Ordering::Relaxed) {
            return Err(StorageError::FaultyDisk.into());
        }
        let wait = self.next_read.lock().unwrap().take();
        if let Some(wait) = wait {
            wait.notified().await;
        }
        let raw = self.raw.lock().unwrap();
        let buf = raw.get(&(volume, path)).ok_or_else(|| self.missing.clone())?;
        Ok(RawFileInfo { buf: Some(buf.clone()) })
    }

    async fn disk_info(&self, _: &Ctx, options: DiskInfoOptions) -> Result<DiskInfo> {
        self.metrics_requests.lock().unwrap().push(options.metrics);
        self.probe.clone().expect("unexpected disk info lookup").map_err(Error::new)
    }
    async fn ns_scanner(&self, ctx: &Ctx, mut cache: DataUsageCache, options: NSScannerOpts) -> Result<DataUsageCache> {
        let name = cache.info.name.clone();
        self.scanned.lock().unwrap().push((name.clone(), cache.info.next_cycle, cache.info.skip_healing));
        if self.first_scan_paused.swap(false, Ordering::Relaxed) {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        if self.scan_cancels.load(Ordering::Relaxed) {
            ctx.cancel();
            return Err(StorageError::FaultyDisk.into());
        }
        let result = self.scan_results.lock().unwrap().get(&name).cloned().expect("unexpected namespace scan");
        let usage = result?;
        assert!(!(options.should_sleep)());
        options.updates.expect("the set receives scan updates").send(usage.clone()).await.unwrap();
        cache.replace(&name, "", usage);
        Ok(cache)
    }
    async fn make_vol(&self, _: &Ctx, volume: String) -> Result<()> {
        if let Some(error) = self.make_vol_failure.lock().unwrap().take() {
            return Err(error.into());
        }
        let mut directories = self.directories.lock().unwrap();
        let directories = directories.as_mut().expect("unexpected volume creation");
        if directories.insert(volume.trim_end_matches('/').to_owned()) {
            Ok(())
        } else {
            Err(StorageError::VolumeExists.into())
        }
    }
    async fn make_vol_bulk(&self, _: &Ctx, _: Vec<String>) -> Result<()> {
        panic!("unexpected bulk volume creation")
    }
    async fn list_vols(&self, _: &Ctx) -> Result<Vec<VolInfo>> {
        panic!("unexpected volume listing")
    }
    async fn stat_vol(&self, _: &Ctx, _: String) -> Result<VolInfo> {
        panic!("unexpected volume lookup")
    }
    async fn delete_vol(&self, _: &Ctx, _: String, _: bool) -> Result<()> {
        panic!("unexpected volume deletion")
    }
    async fn walk_dir(&self, _: &Ctx, _: WalkDirOptions, _: &mut (dyn AsyncWrite + Unpin + Send)) -> Result<()> {
        panic!("unexpected directory walk")
    }
    async fn delete_version(
        &self,
        _: &Ctx,
        path: StoragePath,
        info: FileInfo,
        options: DeleteVersionOpts,
    ) -> Result<()> {
        self.change_metadata(path, options.force_del_marker && info.deleted, |metadata| {
            metadata.delete_version(info).map(drop)
        })
    }
    async fn delete_versions(
        &self,
        ctx: &Ctx,
        volume: String,
        entries: Vec<FileInfoVersions>,
        options: DeleteOptions,
    ) -> Vec<Option<Error>> {
        let mut results = Vec::with_capacity(entries.len());
        for entry in entries {
            let mut result = None;
            for version in entry.versions {
                let path = StoragePath::new(&volume, &entry.name);
                let options = DeleteVersionOpts {
                    force_del_marker: version.deleted,
                    opts: options.clone(),
                };
                if let Err(error) = self.delete_version(ctx, path, version, options).await {
                    result = Some(error);
                }
            }
            results.push(result);
        }
        results
    }
    async fn delete_bulk(&self, _: &Ctx, _: String, _: Vec<String>) -> Result<()> {
        panic!("unexpected bulk deletion")
    }
    async fn write_metadata(&self, _: &Ctx, _: String, path: StoragePath, info: FileInfo) -> Result<()> {
        self.change_metadata(path, true, |metadata| metadata.add_version(info))
    }
    async fn update_metadata(&self, _: &Ctx, path: StoragePath, info: FileInfo, _: UpdateMetadataOpts) -> Result<()> {
        self.update_attempts.fetch_add(1, Ordering::Relaxed);
        if let Some(answer) = &*self.update_failure.lock().unwrap() {
            return Err(answer());
        }
        if self.fail_update.swap(false, Ordering::Relaxed) {
            return Err(StorageError::FaultyDisk.into());
        }
        self.change_metadata(path, false, |metadata| metadata.update_object_version(info))
    }
    async fn read_version(&self, ctx: &Ctx, loc: VersionLoc, options: ReadOptions) -> Result<FileInfo> {
        let StoragePath { volume, path } = loc.path;
        let raw = match self.read_xl(ctx, volume.clone(), path.clone(), options.read_data).await {
            Err(error) if !loc.version_id.is_empty() && s3lite_errkit::has(&error, &StorageError::FileNotFound) => {
                return Err(StorageError::FileVersionNotFound.into());
            }
            result => result?,
        };
        get_file_info(
            raw.buf.as_deref().unwrap(),
            &volume,
            &path,
            &loc.version_id,
            FileInfoOpts {
                data: options.read_data,
                incl_free_versions: options.incl_free_versions,
                ..Default::default()
            },
        )
    }
    async fn rename_data(
        &self,
        _: &Ctx,
        paths: RenameMove,
        info: FileInfo,
        _: RenameOptions,
    ) -> Result<RenameDataResp> {
        assert_eq!(paths.src.volume, SysDirs::standard().tmp());
        if let Some(error) = self.rename_failure.lock().unwrap().as_ref() {
            return Err(error.clone().into());
        }
        self.renamed.lock().unwrap().push(info.clone());
        if info.inline_data() {
            self.change_metadata(paths.dst, true, |metadata| metadata.add_version(info))?;
            return Ok(self.rename_response());
        }

        let mut files = self.files.lock().unwrap();
        let staged: Vec<_> = info.parts.iter().map(|part| {
            let suffix = format!("{}/part.{}", info.data_dir, part.number);
            let source = (paths.src.volume.clone(), format!("{}/{suffix}", paths.src.path));
            let target = (paths.dst.volume.clone(), format!("{}/{suffix}", paths.dst.path));
            (source, target)
        }).collect();
        if staged.iter().any(|(source, _)| !files.contains_key(source)) {
            return Err(StorageError::FileNotFound.into());
        }
        self.change_metadata(paths.dst, true, |metadata| metadata.add_version(info))?;
        for (source, target) in staged {
            let bytes = files.remove(&source).unwrap();
            files.insert(target, bytes);
        }
        Ok(RenameDataResp::default())
    }
    async fn list_dir(&self, _: &Ctx, _: String, path: StoragePath, _: isize) -> Result<Vec<String>> {
        if let Some(error) = self.list_failure.lock().unwrap().take() {
            return Err(error.into());
        }
        if let Some(entries) = self.list_entries.lock().unwrap().as_ref() {
            return Ok(entries.clone());
        }
        let name = format!("{}/{}", path.volume, path.path.trim_end_matches('/'));
        let directories = self.directories.lock().unwrap();
        let directories = directories.as_ref().expect("unexpected directory listing");
        if directories.contains(&name) {
            Ok(Vec::new())
        } else {
            Err(StorageError::FileNotFound.into())
        }
    }
    async fn read_file(
        &self,
        _: &Ctx,
        _: StoragePath,
        _: FileSlice<'_>,
        _: Option<&mut BitrotVerifier>,
    ) -> Result<i64> {
        panic!("unexpected file read")
    }
    async fn append_file(&self, _: &Ctx, _: String, _: String, _: Vec<u8>) -> Result<()> {
        panic!("unexpected file append")
    }
    async fn create_file(&self, _: &Ctx, _: String, path: StoragePath, source: FileSource<'_>) -> Result<()> {
        assert_eq!(path.volume, SysDirs::standard().tmp());
        let mut bytes = Vec::new();
        let actual = source.reader.read_to_end(&mut bytes).await? as i64;
        if source.size >= 0 {
            assert_eq!(actual, source.size);
        }
        if self.fail_shard.swap(false, Ordering::Relaxed) {
            return Err(StorageError::FaultyDisk.into());
        }
        let old = self.files.lock().unwrap().insert((path.volume, path.path), bytes);
        assert!(old.is_none());
        Ok(())
    }
    async fn read_file_stream(
        &self,
        _: &Ctx,
        path: StoragePath,
        offset: i64,
        length: i64,
    ) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        if self.crash_stream.load(Ordering::Relaxed) {
            panic!("the shard reader of {} crashed while reading", path.path);
        }
        let files = self.files.lock().unwrap();
        let bytes = files.get(&(path.volume, path.path)).ok_or(StorageError::FileNotFound)?;
        let mut reader = Cursor::new(bytes.clone());
        reader.set_position(u64::try_from(offset).unwrap());
        Ok(Box::new(reader.take(u64::try_from(length).unwrap())))
    }
    async fn rename_file(&self, _: &Ctx, _: RenameMove) -> Result<()> {
        panic!("unexpected file rename")
    }
    async fn rename_part(&self, _: &Ctx, _: RenameMove, _: Vec<u8>, _: String) -> Result<()> {
        panic!("unexpected part rename")
    }
    async fn check_parts(&self, _: &Ctx, volume: String, path: String, file_info: FileInfo) -> Result<Box<CheckPartsResp>> {
        let files = self.files.lock().unwrap();
        let results = file_info
            .parts
            .iter()
            .map(|part| {
                let key = (volume.clone(), format!("{}/{}/part.{}", path, file_info.data_dir, part.number));
                match files.get(&key) {
                    Some(bytes) if bytes.is_empty() => CHECK_PART_FILE_CORRUPT,
                    Some(_) => CHECK_PART_SUCCESS,
                    None => CHECK_PART_FILE_NOT_FOUND,
                }
            })
            .collect();
        Ok(Box::new(CheckPartsResp { results }))
    }
    async fn delete(&self, _: &Ctx, volume: String, path: String, options: DeleteOptions) -> Result<()> {
        if !options.immediate && let Some(error) = self.delete_failure.lock().unwrap().as_ref() {
            return Err(error.clone().into());
        }
        if !options.recursive {
            let mut directories = self.directories.lock().unwrap();
            let name = format!("{}/{}", volume, path.trim_end_matches('/'));
            directories.as_mut().expect("unexpected directory removal").remove(&name);
            return Ok(());
        }
        let root = path.trim_end_matches('/');
        let outside_tree = |(bucket, key): &(String, String), _: &mut Vec<u8>| {
            let in_tree = key == root || key.strip_prefix(root).is_some_and(|suffix| suffix.starts_with('/'));
            bucket != &volume || !in_tree
        };
        self.files.lock().unwrap().retain(outside_tree);
        if volume == SysDirs::standard().tmp() {
            return Ok(());
        }
        assert!(options.immediate, "prefix deletion is immediate");
        let mut raw = self.raw.lock().unwrap();
        let before = raw.len();
        raw.retain(outside_tree);
        if raw.len() == before { Err(StorageError::FileNotFound.into()) } else { Ok(()) }
    }
    async fn verify_file(&self, _: &Ctx, _: String, _: String, _: FileInfo) -> Result<Box<CheckPartsResp>> {
        panic!("unexpected file verification")
    }
    async fn stat_info_file(&self, _: &Ctx, _: String, _: String, _: bool) -> Result<Vec<StatInfo>> {
        panic!("unexpected file lookup")
    }
    async fn read_parts(&self, _: &Ctx, _: String, _: Vec<String>) -> Result<Vec<Option<Box<ObjectPartInfo>>>> {
        panic!("unexpected multipart read")
    }
    async fn clean_abandoned_data(&self, _: &Ctx, bucket: String, key: String) -> Result<()> {
        self.cleanup_calls.lock().unwrap().push((bucket, key));
        if self.fail_write.swap(false, Ordering::Relaxed) {
            return Err(StorageError::FaultyDisk.into());
        }
        Ok(())
    }
    async fn write_all(&self, _: &Ctx, _: String, _: String, _: Vec<u8>) -> Result<()> {
        panic!("unexpected file write")
    }
    async fn read_all(&self, _: &Ctx, _: String, _: String) -> Result<Vec<u8>> {
        panic!("unexpected full file read")
    }
}
