use super::*;

pub(super) const DISK_ID: &str = "disk-a";

/// A version id is encoded as bytes in xl.meta, so it has to be a UUID.
pub(super) const V1: &str = "11111111-1111-4111-8111-111111111111";

pub(super) const V2: &str = "22222222-2222-4222-8222-222222222222";

pub(super) const DATA_DIR: &str = "33333333-3333-4333-8333-333333333333";

pub(super) const OTHER_DIR: &str = "44444444-4444-4444-8444-444444444444";

pub(super) const V3: &str = "55555555-5555-4555-8555-555555555555";

pub(super) const FORMAT: &str = concat!(
    r#"{"version":"1","format":"xl","id":"d","#,
    r#""xl":{"version":"3","this":"disk-a","sets":[["disk-a"]],"distributionAlgo":"SIPMOD+PARITY"}}"#
);

/// The same layout with the legacy CRCMOD distribution: such a drive still holds xl.json objects of an older format.
pub(super) const FORMAT_LEGACY: &str = concat!(
    r#"{"version":"1","format":"xl","id":"d","#,
    r#""xl":{"version":"3","this":"disk-a","sets":[["disk-a"]],"distributionAlgo":"CRCMOD"}}"#
);

pub(super) fn is(err: &Error, want: StorageError) -> bool {
    s3lite_errkit::has(err, &want)
}

/// What the doubles of the engine hooks did, so that a test can see what the wrapper handed them.
#[derive(Default)]
pub(super) struct Hooks {
    pub(super) walked: AtomicI32,
    pub(super) scanner_slept: AtomicBool,
}

pub(super) struct ApiHost {
    pub(super) bus: crate::host::TraceBus,
    pub(super) os: OsMetrics,
    pub(super) hooks: Hooks,
    pub(super) inline_block: i64,
    pub(super) odirect: bool,
    pub(super) erasure_sd: bool,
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

pub(super) struct Drive {
    pub(super) host: Arc<ApiHost>,
    pub(super) directory: std::path::PathBuf,
    pub(super) storage: Arc<XlStorage>,
    pub(super) disk: Arc<XlStorageDiskIDCheck>,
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
pub(super) fn drive(tag: &str, formatted: bool) -> Drive {
    drive_with(tag, if formatted { FORMAT } else { "" }, false)
}

/// The same drive with a chosen `format.json` (an empty name formats nothing) and, with `clean_up`, the cleaner of an
/// immediate purge that the server starts when it opens a drive.
pub(super) fn drive_with(tag: &str, format: &str, clean_up: bool) -> Drive {
    drive_with_inline(tag, format, clean_up, 128 * 1024, false, false)
}

/// The same drive with the inline block of its host answered as `inline_block` (zero or less means the server has
/// no inline block configured at all).
pub(super) fn drive_with_inline(tag: &str, format: &str, clean_up: bool, inline_block: i64, odirect: bool, erasure_sd: bool) -> Drive {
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
pub(super) fn drive_odirect(tag: &str) -> Drive {
    drive_with_inline(tag, FORMAT, false, 128 * 1024, true, false)
}

/// A drive of a set of SD cards in a deployment that keeps direct I/O on: the host asks for it, the drive refuses it.
pub(super) fn drive_sd(tag: &str) -> Drive {
    drive_with_inline(tag, FORMAT, false, 128 * 1024, true, true)
}

/// A version of an object stored inline: no data directory, so its whole content lives in `xl.meta`.
pub(super) fn inline_version(volume: &str, name: &str, version_id: &str, payload: &[u8]) -> FileInfo {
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

// --- RenameData: the drive writes the new metadata of an object and moves it into its final place -------

/// A rename inside one volume: `from` is the name the object layer staged the object under.
pub(super) fn rename_within(volume: &str, from: &str, to: &str) -> RenameMove {
    RenameMove { src: StoragePath::new(volume, from), dst: StoragePath::new(volume, to) }
}

/// A version whose payload lives in a data directory of its own instead of inline in `xl.meta`.
pub(super) fn staged_version(volume: &str, name: &str, version_id: &str, data_dir: &str) -> FileInfo {
    let mut info = inline_version(volume, name, version_id, b"");
    info.data = None;
    info.data_dir = data_dir.to_string();
    info.size = 4;
    info.parts = vec![ObjectPartInfo { number: 1, size: 4, actual_size: 4, mod_time: info.mod_time, ..Default::default() }];
    info
}

/// One version of an object as the drive answers it; an empty `version_id` asks for the current one.
pub(super) async fn read_one(disk: &XlStorageDiskIDCheck, ctx: &Ctx, volume: &str, name: &str, version_id: &str) -> FileInfo {
    disk.read_version(ctx, VersionLoc { path: StoragePath::new(volume, name), version_id: version_id.to_string(), ..Default::default() }, ReadOptions::default()).await.unwrap()
}

// --- The read calls of the drive itself: what one read asks the disk for ----------------------------

/// A version of a versioned object whose payload sits in `xl.meta` and whose metadata names a data directory:
/// the state of an object written without the inline-data marker, which the drive has to resolve on read.
pub(super) fn inline_part_version(name: &str, version_id: &str, data_dir: &str, payload: &[u8]) -> FileInfo {
    let mut info = inline_version("photos", name, version_id, payload);
    info.data_dir = data_dir.to_string();
    info
}

/// One version as the drive itself answers it; `read_data` asks for the payload along with the metadata.
pub(super) async fn one_version(storage: &XlStorage, ctx: &Ctx, name: &str, version_id: &str, read_data: bool) -> Result<FileInfo> {
    let loc = VersionLoc { path: StoragePath::new("photos", name), version_id: version_id.to_string(), ..Default::default() };
    storage.read_version(ctx, &loc, ReadOptions { read_data, ..Default::default() }).await
}

/// The `xl.meta` of `name` written by the drive itself.
pub(super) async fn put_version(storage: &XlStorage, ctx: &Ctx, name: &str, version: FileInfo) {
    storage.write_metadata(ctx, MetaTarget { origvolume: "", volume: "photos", path: name }, version).await.unwrap();
}

/// A plain file of the volume: `<drive>/<volume>/<name>` holds `bytes`.
pub(super) fn put_file(directory: &std::path::Path, volume: &str, name: &str, bytes: &[u8]) {
    let path = directory.join(volume).join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, bytes).unwrap();
}

/// A body that breaks while it is read: the network of a PUT that dies in the middle of an upload.
pub(super) struct BrokenReader;

impl std::io::Read for BrokenReader {
    fn read(&mut self, _buffer: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::from_raw_os_error(libc::EIO))
    }
}
