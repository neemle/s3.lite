use anyhow::Result;
use parking_lot::Mutex;
use s3lite_ctx::Ctx;
use s3lite_ports::{
    cmd::healing_tracker::HealingTracker,
    ports::storage::{
        DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StorageAPI, StoragePath, VersionLoc,
    },
};
use s3lite_time::Timestamp;
use s3lite_types::{
    cmd::{
        CHECK_PART_FILE_CORRUPT, CHECK_PART_FILE_NOT_FOUND, CHECK_PART_SUCCESS, CHECK_PART_UNKNOWN,
        CheckPartsResp, DeleteOptions, DiskInfo, DiskInfoOptions, Endpoint, FileInfo, FileInfoOpts, FileInfoVersions,
        ObjectPartInfo, RawFileInfo, RenameDataResp, RenameOptions, StatInfo, StorageError, UpdateMetadataOpts,
        VolInfo, get_file_info, new_endpoint,
    },
    domain::types::typed_errors::RequestError,
    reloc::{
        erasure::{BitrotVerifier, WalkDirOptions},
        usage_cache::{DataUsageCache, DataUsageEntry},
        xl_consts::{NULL_VERSION_ID, ReadOptions},
    },
};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// The capacity a test drive reports: large enough that a write whose size the object layer does
/// not know yet still fits, which is how a real disk answers.
pub(crate) const DISK_TOTAL: u64 = 1 << 40;
pub(crate) const DISK_USED: u64 = 1 << 30;

pub(crate) struct TestDrive {
    pub(crate) endpoint: Endpoint,
    disk_id: Mutex<String>,
    pub(crate) failure: Option<StorageError>,
    lost_by_the_node: AtomicBool,
    /// The capacity this drive reports, so that a test can give the pools of a node different amounts of free space.
    pub(crate) total_space: u64,
    pub(crate) free_space: u64,
    pub(crate) disk_probe_wait: Option<(std::sync::Arc<tokio::sync::Notify>, std::sync::Arc<tokio::sync::Notify>)>,
    pub(crate) tracker: Option<HealingTracker>,
    volumes: Mutex<Vec<VolInfo>>,
    pub(crate) volume_creation_failure: Option<StorageError>,
    pub(crate) volume_listing_failure: Option<StorageError>,
    pub(crate) volume_deletion_failure: Option<StorageError>,
    /// How long this drive takes to list its volumes, as a drive that hangs.
    pub(crate) volume_listing_delay: Option<std::time::Duration>,
    /// The name whose reads this drive answers only after the delay: a drive too slow for the reader that asked.
    pub(crate) read_delay: Option<(String, std::time::Duration)>,
    /// Whether a read or a walk of a volume the drive does not hold is refused; the other drives of the fixture serve
    /// every volume a test writes into without making it first.
    pub(crate) strict_volumes: bool,
    pub(crate) file_write_failure: Option<StorageError>,
    pub(crate) object_write_failure: Option<(String, StorageError)>,
    /// The error this drive answers every metadata write with from now on, set after a test wrote what it needs: a
    /// drive that goes bad once the object is there. `refused_metadata_writes` counts the writes it refused.
    metadata_write_refusal: Mutex<Option<StorageError>>,
    pub(crate) refused_metadata_writes: Mutex<usize>,
    pub(crate) part_write_failure: Option<StorageError>,
    /// The error this drive answers a namespace scan of a bucket with, so that a test can have the scan of every bucket fail.
    pub(crate) scan_failure: Option<StorageError>,
    /// The error this drive answers the unbounded listing of a directory with (the listing of the uploads of one name),
    /// while it answers everything else, the bounded scans of the uploads included.
    pub(crate) dir_listing_failure: Option<StorageError>,
    pub(crate) cancel_after_rename: Option<(String, Ctx)>,
    pub(crate) version_read_failure: Option<(String, StorageError)>,
    /// The error this drive answers the read of one name with when the read names a version: the latest version of the
    /// name is still read, as by a drive that fails only for a version it is asked for.
    pub(crate) named_version_read_failure: Option<(String, StorageError)>,
    /// The error a test wants the version reads of one name answered with once this drive has refused to delete that
    /// name: the drive that went bad while an operation on the name was already running.
    pub(crate) version_reads_refused_after_a_refused_delete: Mutex<HashMap<String, StorageError>>,
    /// The version read this drive refuses because it already refused to delete that name.
    version_read_refused_after_a_delete: Mutex<Option<(String, StorageError)>>,
    /// The delete of one name this drive answers with an error although it removed the version: the removal reached
    /// the disk and only the answer was lost, which is how a version can be gone although its delete reported a
    /// failure. Each entry is answered once, on the next delete of that name.
    pub(crate) lost_delete_answers: Mutex<VecDeque<(String, StorageError)>>,
    pub(crate) initial_version_read: Mutex<Option<FileInfo>>,
    pub(crate) raw_read_failure: Option<(String, StorageError)>,
    /// The refusals of a raw read that a test wants only the first times it happens: each entry is answered once,
    /// on the next read of that path, and the read after it is answered normally.
    pub(crate) raw_read_refusals: Mutex<VecDeque<(String, StorageError)>>,
    /// The path of every raw read this drive was asked for, in order, so that a test can see how often a read was tried.
    pub(crate) raw_reads: Mutex<Vec<String>>,
    pub(crate) raw_read_delay: Option<(String, std::time::Duration)>,
    pub(crate) initial_raw_versions: Mutex<Option<(String, Vec<FileInfo>)>>,
    pub(crate) corrupt_object_metadata: Vec<(String, String)>,
    versions: Mutex<HashMap<(String, String), Vec<FileInfo>>>,
    files: Mutex<HashMap<(String, String), Vec<u8>>>,
    pub(crate) delete_failures: Mutex<VecDeque<StorageError>>,
    pub(crate) walk_failures: Mutex<VecDeque<StorageError>>,
    /// The gate a test holds on the listing of a directory: every drive of the set says that it reached the
    /// listing and waits until the test opens the gate. A watch and not a Notify: the drives of a set are walked
    /// at the same time, and a Notify releases one of them and leaves the rest of the set waiting forever.
    pub(crate) listing_wait: Option<(std::sync::Arc<tokio::sync::watch::Sender<bool>>, std::sync::Arc<tokio::sync::watch::Sender<bool>>)>,
    pub(crate) initial_walk_entries: Mutex<Option<Vec<crate::MetaCacheEntry>>>,
    pub(crate) deleted_versions: Mutex<Vec<String>>,
    pub(crate) abandoned_cleanups: Mutex<Vec<(String, String)>>,
}

impl TestDrive {
    /// Answers the version reads of one name with `error` once this drive has refused to delete that name, as a drive
    /// that went bad while an operation on the name was already running.
    pub(crate) fn refuse_version_reads_after_a_refused_delete(&self, name: &str, error: StorageError) {
        self.version_reads_refused_after_a_refused_delete.lock().insert(name.to_string(), error);
    }

    /// Answers the delete of one name with `error` although the drive removes the version: the removal reached the
    /// disk and only the answer was lost.
    pub(crate) fn lose_delete_answer(&self, name: &str, error: StorageError) {
        self.lost_delete_answers.lock().push_back((name.to_string(), error));
    }

    /// Refuses every metadata write from now on with `error`.
    pub(crate) fn refuse_metadata_writes(&self, error: StorageError) {
        *self.metadata_write_refusal.lock() = Some(error);
    }

    /// Stops answering as a drive the node can no longer reach, after it already holds what a test wrote.
    pub(crate) fn go_offline(&self) {
        self.lost_by_the_node.store(true, Ordering::SeqCst);
    }

    /// The pause of a listing: say that this drive reached it, and wait until the test opens the gate.
    async fn hold_listing(&self) {
        let Some((arrived, open)) = &self.listing_wait else { return };
        let _ = arrived.send(true);
        let mut gate = open.subscribe();
        while !*gate.borrow_and_update() {
            if gate.changed().await.is_err() {
                break;
            }
        }
    }

    pub(crate) fn new(path: &str) -> Self {
        Self {
            endpoint: new_endpoint(path).unwrap(),
            disk_id: Mutex::new(crate::must_get_uuid()),
            failure: None,
            lost_by_the_node: AtomicBool::new(false),
            total_space: DISK_TOTAL,
            free_space: DISK_TOTAL - DISK_USED,
            disk_probe_wait: None,
            tracker: None,
            volumes: Mutex::new(Vec::new()),
            volume_creation_failure: None,
            volume_listing_failure: None,
            volume_deletion_failure: None,
            volume_listing_delay: None,
            read_delay: None,
            strict_volumes: false,
            file_write_failure: None,
            object_write_failure: None,
            metadata_write_refusal: Mutex::new(None),
            refused_metadata_writes: Mutex::new(0),
            part_write_failure: None,
            scan_failure: None,
            dir_listing_failure: None,
            cancel_after_rename: None,
            version_read_failure: None,
            named_version_read_failure: None,
            version_reads_refused_after_a_refused_delete: Mutex::new(HashMap::new()),
            version_read_refused_after_a_delete: Mutex::new(None),
            lost_delete_answers: Mutex::new(VecDeque::new()),
            initial_version_read: Mutex::new(None),
            raw_read_failure: None,
            raw_read_refusals: Mutex::new(VecDeque::new()),
            raw_reads: Mutex::new(Vec::new()),
            raw_read_delay: None,
            initial_raw_versions: Mutex::new(None),
            corrupt_object_metadata: Vec::new(),
            versions: Mutex::new(HashMap::new()),
            files: Mutex::new(HashMap::new()),
            delete_failures: Mutex::new(VecDeque::new()),
            walk_failures: Mutex::new(VecDeque::new()),
            listing_wait: None,
            initial_walk_entries: Mutex::new(None),
            deleted_versions: Mutex::new(Vec::new()),
            abandoned_cleanups: Mutex::new(Vec::new()),
        }
    }

    /// Whether this drive still holds the metadata of any version of the object.
    pub(crate) fn holds_object(&self, bucket: &str, object: &str) -> bool {
        let key = (bucket.to_string(), object.to_string());
        self.versions.lock().get(&key).map_or(false, |versions| !versions.is_empty())
    }

    /// Makes this drive hold exactly these bytes as the xl.meta of the object, as a drive whose file was written by
    /// something else or rotted on the disk does.
    pub(crate) fn hold_xl_meta(&self, bucket: &str, object: &str, bytes: Vec<u8>) {
        self.files.lock().insert((bucket.to_string(), format!("{object}/xl.meta")), bytes);
    }

    /// Rewrites the versions this drive holds of the object, as a metadata write only this drive saw does.
    pub(crate) fn alter_versions(&self, bucket: &str, object: &str, change: impl Fn(&mut FileInfo)) {
        if let Some(versions) = self.versions.lock().get_mut(&(bucket.to_string(), object.to_string())) {
            versions.iter_mut().for_each(change);
        }
    }

    /// A plain file of the directory of an object, such as the xl.json a drive of an older release left behind.
    pub(crate) fn hold_plain_file(&self, bucket: &str, object: &str, file: &str, bytes: Vec<u8>) {
        self.files.lock().insert((bucket.to_string(), format!("{object}/{file}")), bytes);
    }

    pub(crate) fn seed_volumes(&self, volumes: &[VolInfo]) {
        self.volumes.lock().extend_from_slice(volumes);
    }

    fn allow_object_write(&self, object: &str) -> Result<()> {
        if let Some((name, error)) = &self.object_write_failure
            && name == object
        {
            return Err((*error).into());
        }
        Ok(())
    }

    fn store_version(&self, path: StoragePath, mut file_info: FileInfo) {
        file_info.volume.clone_from(&path.volume);
        file_info.name.clone_from(&path.path);
        let mut records = self.versions.lock();
        let versions = records.entry((path.volume, path.path)).or_default();
        versions.retain(|version| version_key(&version.version_id) != version_key(&file_info.version_id));
        versions.push(file_info);
    }

    /// The xl.meta a drive is left with when a write replaced a tiered version of the name: the entry of the new
    /// version, and the free-version record of the remote copy the replaced version pointed at. The record is
    /// written by XlMetaV2::add_free_version, the very rule a real drive applies to a rename that replaces the
    /// null version of a bucket (s3lite-xl-storage/src/cmd/xl_storage/error_glob.rs:31), so the bytes on the drive
    /// are the bytes a real drive holds after such a write.
    pub(crate) fn record_freed_tier_version(&self, bucket: &str, object: &str) -> Result<()> {
        let held = {
            let records = self.versions.lock();
            records.get(&(bucket.to_string(), object.to_string())).cloned().unwrap_or_default()
        };
        let replaced = held.first().cloned().ok_or(StorageError::FileNotFound)?;
        let mut metadata = crate::XlMetaV2::default();
        for version in held {
            metadata.add_version(version)?;
        }
        let mut freed = replaced.clone();
        freed.set_tier_free_version_id(&crate::must_get_uuid());
        metadata.add_free_version(freed)?;
        // The write that replaced the tiered version carries no transition fields of its own.
        let mut replacing = replaced;
        replacing.transition_status.clear();
        replacing.transition_tier.clear();
        replacing.transitioned_obj_name.clear();
        replacing.transition_version_id.clear();
        metadata.add_version(replacing)?;
        self.files.lock().insert((bucket.to_string(), format!("{object}/xl.meta")), metadata.append_to(Vec::new())?);
        Ok(())
    }

    async fn delay_read(&self, path: &str) {
        if let Some((name, delay)) = &self.read_delay
            && name == path
        {
            tokio::time::sleep(*delay).await;
        }
    }

    // Removes one version of one name, or adds the delete marker the request carries. A name is held
    // either as the xl.meta bytes a multipart completion left behind, where the real metadata answers,
    // or as the records of the versions written to it.
    fn remove_version(&self, volume: &str, path: &str, file_info: FileInfo, force_del_marker: bool) -> Result<()> {
        let lost_answer = {
            let mut lost = self.lost_delete_answers.lock();
            if lost.front().is_some_and(|(name, _)| name == path) { lost.pop_front().map(|(_, error)| error) } else { None }
        };
        if let Some(failure) = self.delete_failures.lock().pop_front() {
            if let Some(error) = self.version_reads_refused_after_a_refused_delete.lock().remove(path) {
                *self.version_read_refused_after_a_delete.lock() = Some((path.to_string(), error));
            }
            return Err(failure.into());
        }
        match (self.apply_removal(volume, path, file_info, force_del_marker), lost_answer) {
            (Err(error), _) => Err(error),
            (Ok(()), Some(failure)) => Err(failure.into()),
            (Ok(()), None) => Ok(()),
        }
    }

    // The removal itself, without the failures a test queues for the delete.
    fn apply_removal(&self, volume: &str, path: &str, file_info: FileInfo, force_del_marker: bool) -> Result<()> {
        if force_del_marker {
            self.allow_object_write(path)?;
        }
        let raw_path = (volume.to_string(), format!("{path}/xl.meta"));
        {
            let mut files = self.files.lock();
            if let Some(bytes) = files.get_mut(&raw_path) {
                let mut metadata = crate::XlMetaV2::default();
                metadata.load_or_convert(bytes)?;
                metadata.delete_version(file_info)?;
                if metadata.versions.is_empty() {
                    files.remove(&raw_path);
                } else {
                    *bytes = metadata.append_to(Vec::new())?;
                }
                return Ok(());
            }
        }
        let mut records = self.versions.lock();
        // A delete marker is a new version of the name: as the real drive adds the marker to
        // xl.meta beside the versions it holds, the record is appended and the older ones stay.
        // force_del_marker only lets the real drive create the xl.meta of a name it holds none
        // of (s3lite-xl-storage/src/cmd/xl_storage/xl_storage_write_read.rs:48); a request that
        // carries no marker removes the version it names, with the flag or without it.
        if file_info.deleted {
            let versions = records.entry((volume.to_string(), path.to_string())).or_default();
            versions.retain(|version| version_key(&version.version_id) != version_key(&file_info.version_id));
            versions.push(file_info);
            return Ok(());
        }
        let Some(versions) = records
            .get_mut(&(volume.to_string(), path.to_string()))
            .filter(|versions| !versions.is_empty())
        else {
            return Err(StorageError::FileNotFound.into());
        };
        let index = versions
            .iter()
            .position(|version| version_key(&version.version_id) == version_key(&file_info.version_id));
        let Some(index) = index else {
            return Err(StorageError::FileVersionNotFound.into());
        };
        // A transitioned version stays on the drive: as the real xl.meta rewrites the entry with the tier
        // fields and drops only the data of the version, the record keeps the name and the tier tells where
        // its bytes went.
        if file_info.transition_status == s3lite_bucket_rules::internal::bucket::lifecycle::TRANSITION_COMPLETE {
            versions[index] = file_info.clone();
            if !file_info.data_dir.is_empty() {
                let prefix = format!("{path}/{}/", file_info.data_dir);
                self.files.lock().retain(|(volume_of, path_of), _| !(volume_of == volume && path_of.starts_with(&prefix)));
            }
            return Ok(());
        }
        versions.remove(index);
        self.deleted_versions.lock().push(file_info.version_id);
        Ok(())
    }

    fn xl_metadata(versions: &[FileInfo]) -> Result<Vec<u8>> {
        let mut metadata = crate::XlMetaV2::default();
        for version in versions {
            metadata.add_version(version.clone())?;
        }
        metadata.append_to(Vec::new())
    }

    /// The metacache entry this drive answers for one name it holds: the name and the metadata of every
    /// version of it, exactly as the walk of the drive streams it.
    pub(crate) fn entry_for(&self, bucket: &str, object: &str) -> Option<crate::MetaCacheEntry> {
        let versions = self.versions.lock().get(&(bucket.to_string(), object.to_string()))?.clone();
        Some(crate::MetaCacheEntry { name: object.to_string(), metadata: Self::xl_metadata(&versions).ok()?, ..Default::default() })
    }

    /// Answers a read or a walk of a volume the drive does not hold with the volume that is missing, as a real drive
    /// does, when the drive is strict about its volumes.
    fn require_volume(&self, volume: &str) -> Result<()> {
        if !self.strict_volumes || self.volumes.lock().iter().any(|known| known.name == volume) {
            return Ok(());
        }
        Err(StorageError::VolumeNotFound.into())
    }

    fn scan_entries(&self, options: &WalkDirOptions) -> Result<Vec<crate::MetaCacheEntry>> {
        let prefix = if options.base_dir.is_empty() {
            String::new()
        } else {
            format!("{}/", options.base_dir.trim_end_matches('/'))
        };
        let matches = |bucket: &str, object: &str| {
            bucket == options.bucket
                && object >= options.forward_to.as_str()
                && object.strip_prefix(&prefix).is_some_and(|relative| {
                    relative.starts_with(&options.filter_prefix) && (options.recursive || !relative.contains('/'))
                })
        };
        let mut ordered = BTreeMap::new();
        for ((bucket, object), versions) in self.versions.lock().iter() {
            if matches(bucket, object) && !versions.is_empty() {
                ordered.insert(object.clone(), Self::xl_metadata(versions)?);
            }
        }
        for ((bucket, path), metadata) in self.files.lock().iter() {
            if let Some(object) = path.strip_suffix("/xl.meta")
                && matches(bucket, object)
            {
                ordered.insert(object.to_owned(), metadata.clone());
            }
        }
        // A walk that does not descend reports the directories it stops at, which is what a drive answers;
        // such an entry carries no metadata, only the name with its trailing slash.
        if !options.recursive {
            let records = self.versions.lock();
            let files = self.files.lock();
            let mut directories: BTreeSet<String> = BTreeSet::new();
            for (bucket, object) in records.keys().chain(files.keys()) {
                if bucket != &options.bucket {
                    continue;
                }
                let Some(relative) = object.strip_prefix(prefix.as_str()) else { continue };
                if !relative.starts_with(options.filter_prefix.as_str()) {
                    continue;
                }
                let Some(first) = relative.split('/').next() else { continue };
                if relative.len() == first.len() {
                    continue;
                }
                directories.insert(format!("{prefix}{first}/"));
            }
            for directory in directories {
                if directory.as_str() >= options.forward_to.as_str() {
                    ordered.entry(directory).or_default();
                }
            }
        }
        let limit = if options.limit > 0 {
            options.limit as usize
        } else {
            usize::MAX
        };
        Ok(ordered
            .into_iter()
            .take(limit)
            .map(|(name, metadata)| crate::MetaCacheEntry {
                name,
                metadata,
                ..Default::default()
            })
            .collect())
    }
}

fn version_key(id: &str) -> &str {
    if id.is_empty() { NULL_VERSION_ID } else { id }
}

#[async_trait::async_trait]
impl StorageAPI for TestDrive {
    fn string(&self) -> String {
        self.endpoint.string()
    }

    fn is_online(&self) -> bool {
        !self.lost_by_the_node.load(Ordering::SeqCst)
            && !matches!(
                self.failure,
                Some(StorageError::DiskNotFound | StorageError::FaultyDisk)
            )
    }

    fn last_conn(&self) -> Timestamp {
        Timestamp::now()
    }

    fn is_local(&self) -> bool {
        self.endpoint.is_local
    }

    fn hostname(&self) -> String {
        self.endpoint.host.clone()
    }

    fn endpoint(&self) -> Endpoint {
        self.endpoint.clone()
    }

    fn close(&self) -> Result<()> {
        Ok(())
    }

    fn get_disk_id(&self) -> Result<String> {
        Ok(self.disk_id.lock().clone())
    }

    fn set_disk_id(&self, id: &str) {
        id.clone_into(&mut self.disk_id.lock());
    }

    fn healing(&self) -> Option<HealingTracker> {
        self.tracker.clone()
    }

    async fn disk_info(&self, _: &Ctx, _: DiskInfoOptions) -> Result<DiskInfo> {
        if let Some((started, resume)) = &self.disk_probe_wait {
            started.notify_one();
            resume.notified().await;
        }
        if let Some(error) = self.failure {
            return Err(error.into());
        }
        Ok(DiskInfo {
            endpoint: self.endpoint.string(),
            id: self.get_disk_id()?,
            total: self.total_space,
            used: self.total_space - self.free_space,
            free: self.free_space,
            healing: self.tracker.as_ref().is_some_and(|tracker| !tracker.finished),
            ..Default::default()
        })
    }

    /// The data scan of the bucket the cache names: the totals of the versions this drive holds for it. A real drive
    /// walks the directory of the bucket on its own disk and sizes every object it finds there
    /// (crates/s3lite-scanner/src/xl_storage.rs:224); the names of that directory are exactly the versions this drive
    /// was given, so the in-memory drive counts them and reports the bucket itself as the root of the cache, which is
    /// what the walk of a bucket whose names sit at its root answers: no partial update goes out on the updates
    /// channel of the scan, and the scan closes it by returning, as the real drive does before it answers.
    async fn ns_scanner(&self, ctx: &Ctx, mut cache: DataUsageCache, _options: NSScannerOpts) -> Result<DataUsageCache> {
        if let Some(error) = self.scan_failure {
            return Err(error.into());
        }
        if let Some(error) = ctx.err() {
            return Err(error.into());
        }
        let bucket = cache.info.name.clone();
        let mut entry = DataUsageEntry::default();
        let mut names: BTreeSet<&str> = BTreeSet::new();
        let held = self.versions.lock();
        for ((name, object), versions) in held.iter() {
            if name != &bucket {
                continue;
            }
            names.insert(object);
            for version in versions {
                if version.deleted {
                    entry.delete_markers += 1;
                } else {
                    entry.versions += 1;
                    entry.size += version.size;
                }
            }
        }
        entry.objects = names.len() as u64;
        cache.replace(&bucket, "", entry);
        cache.info.last_update = Timestamp::now();
        Ok(cache)
    }

    async fn make_vol(&self, _: &Ctx, volume: String) -> Result<()> {
        if let Some(error) = self.volume_creation_failure {
            return Err(error.into());
        }
        let mut volumes = self.volumes.lock();
        if volumes.iter().any(|known| known.name == volume) {
            return Err(StorageError::VolumeExists.into());
        }
        volumes.push(VolInfo {
            name: volume,
            created: Timestamp::now(),
            ..Default::default()
        });
        Ok(())
    }

    async fn make_vol_bulk(&self, ctx: &Ctx, volumes: Vec<String>) -> Result<()> {
        for volume in volumes {
            match self.make_vol(ctx, volume).await {
                Err(error) if !s3lite_errkit::has(&error, &StorageError::VolumeExists) => return Err(error),
                _ => {}
            }
        }
        Ok(())
    }

    async fn list_vols(&self, _ctx: &Ctx) -> Result<Vec<VolInfo>> {
        if let Some(delay) = self.volume_listing_delay {
            tokio::time::sleep(delay).await;
        }
        if let Some(error) = self.volume_listing_failure {
            return Err(error.into());
        }
        Ok(self.volumes.lock().clone())
    }

    async fn stat_vol(&self, _: &Ctx, volume: String) -> Result<VolInfo> {
        self.volumes
            .lock()
            .iter()
            .find(|vol| vol.name == volume)
            .cloned()
            .ok_or_else(|| StorageError::VolumeNotFound.into())
    }

    async fn delete_vol(&self, _ctx: &Ctx, volume: String, _force_delete: bool) -> Result<()> {
        if let Some(error) = self.volume_deletion_failure {
            return Err(error.into());
        }
        let mut volumes = self.volumes.lock();
        match volumes.iter().position(|known| known.name == volume) {
            Some(index) => {
                volumes.remove(index);
                Ok(())
            }
            None => Err(StorageError::VolumeNotFound.into()),
        }
    }

    async fn walk_dir(
        &self,
        ctx: &Ctx,
        options: WalkDirOptions,
        output: &mut (dyn AsyncWrite + Unpin + Send),
    ) -> Result<()> {
        self.hold_listing().await;
        if let Some(error) = ctx.err() {
            return Err(error.into());
        }
        if let Some(error) = self.walk_failures.lock().pop_front() {
            return Err(error.into());
        }
        if let Some(error) = self.failure {
            return Err(error.into());
        }
        self.require_volume(&options.bucket)?;
        let initial_entries = self.initial_walk_entries.lock().take();
        let entries = match initial_entries {
            Some(entries) => entries,
            None => self.scan_entries(&options)?,
        };
        let buffer = s3lite_metacache::cmd::BytesBufferWriter::default();
        let mut writer = s3lite_metacache::cmd::new_metacache_writer(Box::new(buffer.clone()), 0);
        let sent = writer.stream().await?;
        for entry in entries {
            sent.send(entry).await?;
        }
        drop(sent);
        writer.close().await?;
        let bytes = std::mem::take(&mut *buffer.0.lock().unwrap());
        output.write_all(&bytes).await?;
        Ok(())
    }

    async fn delete_version(
        &self,
        _: &Ctx,
        path: StoragePath,
        file_info: FileInfo,
        options: DeleteVersionOpts,
    ) -> Result<()> {
        self.remove_version(&path.volume, &path.path, file_info, options.force_del_marker)
    }

    async fn delete_versions(
        &self,
        ctx: &Ctx,
        volume: String,
        versions: Vec<FileInfoVersions>,
        _options: DeleteOptions,
    ) -> Vec<Option<anyhow::Error>> {
        // The real drive applies every version of one entry to the xl.meta of the name in one write,
        // and answers one error per entry; the entry keeps the index of each object for the caller.
        versions
            .into_iter()
            .map(|entry| {
                if let Some(canceled) = ctx.err() {
                    return Some(canceled.into());
                }
                for version in entry.versions {
                    if let Err(error) = self.remove_version(&volume, &entry.name, version, false) {
                        return Some(error);
                    }
                }
                None
            })
            .collect()
    }

    async fn delete_bulk(&self, _ctx: &Ctx, volume: String, paths: Vec<String>) -> Result<()> {
        let mut files = self.files.lock();
        for path in paths {
            files.remove(&(volume.clone(), path));
        }
        Ok(())
    }

    async fn write_metadata(&self, _: &Ctx, _: String, path: StoragePath, file_info: FileInfo) -> Result<()> {
        if let Some(failure) = self.file_write_failure {
            return Err(failure.into());
        }
        if let Some(failure) = *self.metadata_write_refusal.lock() {
            *self.refused_metadata_writes.lock() += 1;
            return Err(failure.into());
        }
        self.allow_object_write(&path.path)?;
        self.store_version(path, file_info);
        Ok(())
    }

    async fn update_metadata(&self, _: &Ctx, path: StoragePath, mut file_info: FileInfo, _: UpdateMetadataOpts) -> Result<()> {
        if let Some(failure) = *self.metadata_write_refusal.lock() {
            *self.refused_metadata_writes.lock() += 1;
            return Err(failure.into());
        }
        // The real drive rewrites only the version of xl.meta that the request names, and refuses a
        // request that carries no metadata at all.
        if file_info.metadata.is_empty() {
            return Err(RequestError::InvalidArgument.into());
        }
        let raw_path = (path.volume.clone(), format!("{}/xl.meta", path.path));
        {
            let mut files = self.files.lock();
            if let Some(bytes) = files.get_mut(&raw_path) {
                let mut metadata = crate::XlMetaV2::default();
                metadata.load_or_convert(bytes)?;
                metadata.update_object_version(file_info)?;
                *bytes = metadata.append_to(Vec::new())?;
                return Ok(());
            }
        }
        file_info.volume.clone_from(&path.volume);
        file_info.name.clone_from(&path.path);
        let missing = if file_info.version_id.is_empty() {
            StorageError::FileNotFound
        } else {
            StorageError::FileVersionNotFound
        };
        let mut records = self.versions.lock();
        let versions = records
            .get_mut(&(path.volume.clone(), path.path.clone()))
            .filter(|versions| !versions.is_empty())
            .ok_or(missing)?;
        let position = versions
            .iter()
            .position(|version| version_key(&version.version_id) == version_key(&file_info.version_id))
            .ok_or(StorageError::FileVersionNotFound)?;
        versions[position] = file_info;
        Ok(())
    }

    async fn read_version(&self, _: &Ctx, loc: VersionLoc, options: ReadOptions) -> Result<FileInfo> {
        let VersionLoc {
            path: StoragePath { volume, path },
            version_id,
            ..
        } = loc;
        self.delay_read(&path).await;
        if let Some((name, error)) = &self.version_read_failure
            && name == &path
        {
            return Err((*error).into());
        }
        if let Some((name, error)) = &self.named_version_read_failure
            && name == &path
            && !version_id.is_empty()
        {
            return Err((*error).into());
        }
        {
            let late = self.version_read_refused_after_a_delete.lock();
            if let Some((name, error)) = late.as_ref()
                && name == &path
            {
                return Err((*error).into());
            }
        }
        {
            let mut initial = self.initial_version_read.lock();
            if initial.as_ref().is_some_and(|version| {
                version.volume == volume && version.name == path && version.version_id == version_id
            }) {
                return Ok(initial.take().unwrap());
            }
        }
        self.require_volume(&volume)?;
        let raw_path = (volume.clone(), format!("{path}/xl.meta"));
        let serialized = self.files.lock().get(&raw_path).cloned();
        let records = self.versions.lock();
        let missing = if version_id.is_empty() {
            StorageError::FileNotFound
        } else {
            StorageError::FileVersionNotFound
        };
        let metadata = if let Some(serialized) = serialized {
            serialized
        } else {
            let versions = records
                .get(&(volume.clone(), path.clone()))
                .filter(|versions| !versions.is_empty())
                .ok_or(missing)?;
            Self::xl_metadata(versions)?
        };
        get_file_info(
            &metadata,
            &volume,
            &path,
            &version_id,
            FileInfoOpts {
                data: options.read_data,
                incl_free_versions: options.incl_free_versions,
                ..Default::default()
            },
        )
    }

    async fn read_xl(&self, _: &Ctx, volume: String, path: String, _: bool) -> Result<RawFileInfo> {
        self.delay_read(&path).await;
        self.require_volume(&volume)?;
        self.raw_reads.lock().push(path.clone());
        let refusal = {
            let mut queued = self.raw_read_refusals.lock();
            if queued.front().is_some_and(|(name, _)| name == &path) {
                queued.pop_front()
            } else {
                None
            }
        };
        if let Some((_, error)) = refusal {
            return Err(error.into());
        }
        if let Some((name, delay)) = &self.raw_read_delay
            && name == &path
        {
            tokio::time::sleep(*delay).await;
        }
        if let Some((name, error)) = &self.raw_read_failure
            && name == &path
        {
            return Err((*error).into());
        }
        {
            let mut initial = self.initial_raw_versions.lock();
            if initial.as_ref().is_some_and(|(object, _)| object == &path) {
                let (_, versions) = initial.take().unwrap();
                return Ok(RawFileInfo {
                    buf: Some(Self::xl_metadata(&versions)?),
                });
            }
        }
        if self.corrupt_object_metadata.contains(&(volume.clone(), path.clone())) {
            return Ok(RawFileInfo { buf: Some(vec![0xc1]) });
        }
        if let Some(bytes) = self
            .files
            .lock()
            .get(&(volume.clone(), format!("{path}/xl.meta")))
            .cloned()
        {
            return Ok(RawFileInfo { buf: Some(bytes) });
        }
        let records = self.versions.lock();
        let Some(versions) = records.get(&(volume, path)).filter(|versions| !versions.is_empty()) else {
            return Err(StorageError::FileNotFound.into());
        };
        Ok(RawFileInfo {
            buf: Some(Self::xl_metadata(versions)?),
        })
    }

    async fn rename_data(
        &self,
        _ctx: &Ctx,
        mv: RenameMove,
        file_info: FileInfo,
        _options: RenameOptions,
    ) -> Result<RenameDataResp> {
        if let Some(error) = self.file_write_failure {
            return Err(error.into());
        }
        self.allow_object_write(&mv.dst.path)?;
        let path = mv.dst.path.clone();
        let mut old_data_dir = String::new();
        if file_info.data.is_none() {
            // The completion of an upload and the commit of a staged restore both rename a directory that
            // holds the data of a new version: the real drive moves that directory under the object name and
            // rewrites the metadata of the object there. It never asks for metadata of the source, which the
            // staged copy of a restore in the tmp volume does not have.
            let staged = (mv.src.volume.clone(), mv.src.path.clone());
            let source = format!("{}/", mv.src.path);
            let staged_files = {
                let files = self.files.lock();
                files
                    .keys()
                    .filter(|(volume, name)| volume == &mv.src.volume && name.starts_with(&source))
                    .map(|(_, name)| name.clone())
                    .collect::<Vec<String>>()
            };
            let staged_meta = {
                let records = self.versions.lock();
                records.get(&staged).is_some_and(|versions| !versions.is_empty())
            };
            if !staged_meta && staged_files.is_empty() {
                return Err(StorageError::FileNotFound.into());
            }
            let previous = {
                let records = self.versions.lock();
                records
                    .get(&(mv.dst.volume.clone(), mv.dst.path.clone()))
                    .and_then(|versions| versions.first())
                    .cloned()
            };
            self.versions.lock().remove(&staged);
            old_data_dir = previous
                .filter(|previous| previous.version_id == file_info.version_id)
                .map_or_else(String::new, |previous| previous.data_dir.clone());
            let mut files = self.files.lock();
            for name in staged_files {
                let bytes = files.remove(&(mv.src.volume.clone(), name.clone())).unwrap();
                let tail = name.strip_prefix(&source).unwrap();
                files.insert((mv.dst.volume.clone(), format!("{}/{tail}", mv.dst.path)), bytes);
            }
        }
        self.store_version(mv.dst, file_info);
        if let Some((name, ctx)) = &self.cancel_after_rename
            && name == &path
        {
            ctx.cancel();
        }
        Ok(RenameDataResp { old_data_dir, ..Default::default() })
    }

    async fn list_dir(&self, _: &Ctx, _: String, directory: StoragePath, count: isize) -> Result<Vec<String>> {
        self.hold_listing().await;
        if let Some(error) = self.failure {
            return Err(error.into());
        }
        if count < 0 && let Some(error) = self.dir_listing_failure {
            return Err(error.into());
        }
        let records = self.versions.lock();
        let present = records
            .iter()
            .filter(|(_, versions)| !versions.is_empty())
            .map(|((volume, name), _)| (volume, name.as_str(), false));
        let files = self.files.lock();
        let raw = files
            .keys()
            .filter_map(|(volume, path)| path.strip_suffix("/xl.meta").map(|name| (volume, name, false)));
        let corrupt = self
            .corrupt_object_metadata
            .iter()
            .map(|(volume, name)| (volume, name.as_str(), false));
        // A part of an upload is a plain file of the upload directory, not an object:
        // it is listed by its own name, without the trailing slash of a directory.
        let plain = files
            .keys()
            .filter(|(_, path)| !path.ends_with("/xl.meta"))
            .map(|(volume, path)| (volume, path.as_str(), true));
        let path = directory.path.trim_end_matches('/');
        let prefix = if path.is_empty() {
            String::new()
        } else {
            format!("{path}/")
        };
        let mut entries = BTreeSet::new();
        for (volume, name, is_file) in present.chain(raw).chain(corrupt).chain(plain) {
            if volume != &directory.volume {
                continue;
            }
            if name == path {
                if !is_file {
                    entries.insert("xl.meta".to_string());
                }
            } else if let Some(tail) = name.strip_prefix(&prefix) {
                if is_file && !tail.contains('/') {
                    entries.insert(tail.to_string());
                } else {
                    let first = tail.split('/').next().unwrap();
                    entries.insert(format!("{first}/"));
                }
            }
        }
        if entries.is_empty() && !directory.path.is_empty() {
            return Err(StorageError::FileNotFound.into());
        }
        let count = usize::try_from(count).unwrap_or(usize::MAX);
        Ok(entries.into_iter().take(count).collect())
    }

    async fn read_file(
        &self,
        _ctx: &Ctx,
        path: StoragePath,
        destination: FileSlice<'_>,
        _verifier: Option<&mut BitrotVerifier>,
    ) -> Result<i64> {
        let files = self.files.lock();
        let stored = files.get(&(path.volume, path.path)).ok_or(StorageError::FileNotFound)?;
        let offset = usize::try_from(destination.offset.max(0)).unwrap_or(usize::MAX);
        if offset >= stored.len() {
            return Ok(0);
        }
        let end = stored.len().min(offset + destination.buf.len());
        let read = end - offset;
        destination.buf[..read].copy_from_slice(&stored[offset..end]);
        Ok(read as i64)
    }

    async fn append_file(&self, _ctx: &Ctx, _volume: String, _path: String, _buffer: Vec<u8>) -> Result<()> {
        panic!("unexpected operation on a test disk: append_file")
    }

    async fn create_file(
        &self,
        _ctx: &Ctx,
        _origvolume: String,
        path: StoragePath,
        source: FileSource<'_>,
    ) -> Result<()> {
        if let Some(error) = self.file_write_failure {
            return Err(error.into());
        }
        let want = usize::try_from(source.size.max(0)).unwrap_or(usize::MAX);
        let mut bytes = Vec::new();
        let mut buffer = vec![0u8; 8 * 1024];
        while bytes.len() < want {
            let read = source.reader.read(&mut buffer).await?;
            if read == 0 {
                break;
            }
            bytes.extend_from_slice(&buffer[..read]);
        }
        self.files.lock().insert((path.volume, path.path), bytes);
        Ok(())
    }

    async fn read_file_stream(
        &self,
        _ctx: &Ctx,
        path: StoragePath,
        offset: i64,
        length: i64,
    ) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        if offset < 0 {
            return Err(RequestError::InvalidArgument.into());
        }
        let stored = self
            .files
            .lock()
            .get(&(path.volume, path.path))
            .cloned()
            .ok_or(StorageError::FileNotFound)?;
        let start = usize::try_from(offset).unwrap_or(usize::MAX).min(stored.len());
        let end = if length < 0 {
            stored.len()
        } else {
            start + usize::try_from(length).unwrap_or(usize::MAX).min(stored.len() - start)
        };
        Ok(Box::new(std::io::Cursor::new(stored[start..end].to_vec())))
    }

    async fn rename_file(&self, _: &Ctx, mv: RenameMove) -> Result<()> {
        let mut files = self.files.lock();
        let payload = files
            .remove(&(mv.src.volume, mv.src.path))
            .ok_or(StorageError::FileNotFound)?;
        files.insert((mv.dst.volume, mv.dst.path), payload);
        Ok(())
    }

    async fn rename_part(&self, _ctx: &Ctx, mv: RenameMove, metadata: Vec<u8>, _skip_parent: String) -> Result<()> {
        if let Some(error) = self.part_write_failure {
            return Err(error.into());
        }
        let mut files = self.files.lock();
        let payload = files.remove(&(mv.src.volume, mv.src.path)).ok_or(StorageError::FileNotFound)?;
        files.insert((mv.dst.volume.clone(), format!("{mv_dst}.meta", mv_dst = mv.dst.path)), metadata);
        files.insert((mv.dst.volume, mv.dst.path), payload);
        Ok(())
    }

    async fn check_parts(
        &self,
        _ctx: &Ctx,
        volume: String,
        path: String,
        file_info: FileInfo,
    ) -> Result<Box<CheckPartsResp>> {
        // The real drive stats part.{n} below path/data_dir of the volume and reports a shard file
        // shorter than the erasure stream of the part as corrupt. A staged part is the payload a
        // create_file of the staging left at exactly that name.
        if file_info.has_negative_part_size() {
            return Err(StorageError::FileCorrupt.into());
        }
        let files = self.files.lock();
        let mut response = CheckPartsResp { results: vec![CHECK_PART_UNKNOWN; file_info.parts.len()] };
        for (index, part) in file_info.parts.iter().enumerate() {
            let part_path = format!("{path}/{}/part.{}", file_info.data_dir, part.number);
            let expected = file_info.erasure.shard_file_size(part.size);
            response.results[index] = match files.get(&(volume.clone(), part_path)) {
                None => CHECK_PART_FILE_NOT_FOUND,
                Some(bytes) if (bytes.len() as i64) < expected => CHECK_PART_FILE_CORRUPT,
                Some(_) => CHECK_PART_SUCCESS,
            };
        }
        Ok(Box::new(response))
    }

    async fn delete(&self, _: &Ctx, volume: String, path: String, options: DeleteOptions) -> Result<()> {
        // A directory delete takes the entry itself and, when it is recursive, everything
        // stored under it: the upload directory of an aborted upload is such a directory.
        // A caller that names a directory keeps its trailing slash on purpose (the real drive
        // retains the suffix, see XlStorage::delete), and on a real drive "dir/" and "dir"
        // name the same entry, so the slash is trimmed before the entry is looked for.
        let directory = path.trim_end_matches('/');
        let prefix = format!("{directory}/");
        let keep = |candidate_volume: &str, candidate_path: &str| {
            candidate_volume != volume
                || (candidate_path != path && candidate_path != directory && (!options.recursive || !candidate_path.starts_with(&prefix)))
        };
        let mut removed = false;
        let mut files = self.files.lock();
        let before = files.len();
        files.retain(|(volume, path), _| keep(volume, path));
        removed |= before != files.len();
        drop(files);
        let mut records = self.versions.lock();
        let before = records.len();
        records.retain(|(volume, path), _| keep(volume, path));
        removed |= before != records.len();
        if !removed {
            return Err(StorageError::FileNotFound.into());
        }
        Ok(())
    }

    async fn verify_file(
        &self,
        _ctx: &Ctx,
        _volume: String,
        _path: String,
        _file_info: FileInfo,
    ) -> Result<Box<CheckPartsResp>> {
        panic!("unexpected operation on a test disk: verify_file")
    }

    async fn stat_info_file(&self, _ctx: &Ctx, _volume: String, _path: String, _glob: bool) -> Result<Vec<StatInfo>> {
        panic!("unexpected operation on a test disk: stat_info_file")
    }

    async fn read_parts(
        &self,
        _ctx: &Ctx,
        volume: String,
        part_meta_paths: Vec<String>,
    ) -> Result<Vec<Option<Box<ObjectPartInfo>>>> {
        let files = self.files.lock();
        Ok(part_meta_paths
            .into_iter()
            .map(|path| {
                let bytes = files.get(&(volume.clone(), path))?;
                let mut info = Box::<ObjectPartInfo>::default();
                info.unmarshal_msg(bytes).ok()?;
                Some(info)
            })
            .collect())
    }

    async fn clean_abandoned_data(&self, _ctx: &Ctx, volume: String, path: String) -> Result<()> {
        // The real drive drops the data directories of the name that no xl.meta version refers to
        // any more; what a test wrote is always referred to, so nothing is dropped.
        self.abandoned_cleanups.lock().push((volume, path));
        Ok(())
    }

    async fn write_all(&self, _: &Ctx, volume: String, path: String, bytes: Vec<u8>) -> Result<()> {
        if let Some(error) = self.file_write_failure {
            return Err(error.into());
        }
        self.files.lock().insert((volume, path), bytes);
        Ok(())
    }

    async fn read_all(&self, _: &Ctx, volume: String, path: String) -> Result<Vec<u8>> {
        self.files
            .lock()
            .get(&(volume, path))
            .cloned()
            .ok_or_else(|| StorageError::FileNotFound.into())
    }

    fn get_disk_loc(&self) -> (isize, isize, isize) {
        (
            self.endpoint.pool_idx as isize,
            self.endpoint.set_idx as isize,
            self.endpoint.disk_idx as isize,
        )
    }
}
