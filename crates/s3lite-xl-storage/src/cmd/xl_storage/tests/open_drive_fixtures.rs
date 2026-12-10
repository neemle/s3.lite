use super::*;

/// `format.json` of a drive that is the only member of the first set of the first pool.
pub(super) const FORMAT: &str = concat!(
    r#"{"version":"1","format":"xl","id":"d","#,
    r#""xl":{"version":"3","this":"disk-a","sets":[["disk-a"]],"distributionAlgo":"SIPMOD+PARITY"}}"#,
);

pub(super) const DISK_ID: &str = "disk-a";

/// A host whose flags the test chooses: whether the server runs in CI, whether the drive is an
/// erasure-set SD card, whether this is a test run, and which drives count as the root disk
/// (`S3LITE_ROOTDISK_THRESHOLD_SIZE`).
pub(super) struct ConfigHost {
    pub(super) bus: crate::host::TraceBus,
    pub(super) os: OsMetrics,
    pub(super) cicd: bool,
    pub(super) erasure_sd: bool,
    pub(super) testing: bool,
    pub(super) root_disk_threshold: u64,
    pub(super) fs_sync: bool,
    pub(super) plan: crate::host_faults_tests::FaultPlan,
}

impl ConfigHost {
    pub(super) fn new() -> Self {
        Self {
            bus: s3lite_kernel::domain::kernel::pubsub::new(8),
            os: OsMetrics::default(),
            cicd: true,
            erasure_sd: false,
            testing: false,
            root_disk_threshold: 0,
            fs_sync: false,
            plan: crate::host_faults_tests::FaultPlan::new(),
        }
    }
}

impl XlStorageHost for ConfigHost {
    fn is_cicd(&self) -> bool {
        self.cicd
    }
    fn is_erasure_sd(&self) -> bool {
        self.erasure_sd
    }
    fn is_testing(&self) -> bool {
        self.testing
    }
    fn root_disk_threshold(&self) -> u64 {
        self.root_disk_threshold
    }
    fn fs_osync(&self) -> bool {
        self.fs_sync
    }
    fn trace(&self) -> crate::host::TraceBus {
        self.bus.clone()
    }
    fn os_metrics(&self) -> &OsMetrics {
        &self.os
    }
    fn os_fault(&self, call: crate::host::OsCall, path: &str) -> Option<std::io::Error> {
        self.plan.answer(call, path)
    }
}

/// The drive of `dir` before it is opened: no format loaded, no DiskInfo cache, no probe of the disk.
pub(super) fn unopened_drive_at(dir: &UnitDir) -> XlStorage {
    let endpoint = new_endpoint(&dir.path()).unwrap();
    format_xl::new_xl_storage_unset(&endpoint, Arc::new(ConfigHost::new()), SysDirs::new(".s3lite.sys").unwrap(), Ctx::background().child())
}

/// A drive opened on a directory of its own, at (pool 0, set 0, drive 0) of the layout. `format` is
/// written as `.s3lite.sys/format.json` before the drive is opened; `None` leaves the drive
/// unformatted and `Some("")` writes the empty file a truncated save leaves behind. The directory is
/// taken away again when the test ends.
pub(super) fn try_open_drive(tag: &str, format: Option<&str>, host: ConfigHost, sys_dir: &str) -> (crate::prelude::Result<Arc<XlStorage>>, UnitDir) {
    let dir = UnitDir::new(tag);
    if let Some(bytes) = format {
        std::fs::create_dir_all(dir.child(".s3lite.sys")).unwrap();
        std::fs::write(dir.child(".s3lite.sys/format.json"), bytes).unwrap();
    }
    let mut endpoint = new_endpoint(&dir.path()).unwrap();
    (endpoint.pool_idx, endpoint.set_idx, endpoint.disk_idx) = (0, 0, 0);
    let opened = new_xl_storage(endpoint, false, Arc::new(host), SysDirs::new(sys_dir).unwrap());
    (opened, dir)
}

/// The usual case: a formatted drive of a server that runs in CI.
pub(super) fn open_drive(tag: &str, format: &str) -> (Arc<XlStorage>, UnitDir) {
    let (opened, dir) = try_open_drive(tag, Some(format), ConfigHost::new(), ".s3lite.sys");
    (opened.unwrap(), dir)
}

/// The same drive for a server whose knobs the test has chosen (`fs_osync` and friends).
pub(super) fn open_drive_with(tag: &str, format: &str, host: ConfigHost) -> (Arc<XlStorage>, UnitDir) {
    let (opened, dir) = try_open_drive(tag, Some(format), host, ".s3lite.sys");
    (opened.unwrap(), dir)
}

/// A drive opened on a directory of its own that holds no format.json at all.
pub(super) fn open_unformatted_drive(tag: &str) -> (Arc<XlStorage>, UnitDir) {
    let (opened, dir) = try_open_drive(tag, None, ConfigHost::new(), ".s3lite.sys");
    (opened.unwrap(), dir)
}

/// The `format.json` of a drive of the old layout: `CRCMOD` is the distribution algorithm of the
/// drives whose objects were written as `xl.json` and never migrated to `xl.meta`.
pub(super) const LEGACY_FORMAT: &str = concat!(
    r#"{"version":"1","format":"xl","id":"d","#,
    r#""xl":{"version":"3","this":"disk-a","sets":[["disk-a"]],"distributionAlgo":"CRCMOD"}}"#,
);

// ---------------------------------------------------------------------------------------------
// The stages of a rename: what a drive does when one step of committing a staged object fails.
// ---------------------------------------------------------------------------------------------

/// A staged version whose payload is inline in its xl.meta, as RenameData receives it.
pub(super) fn inline_upload(volume: &str, name: &str, version_id: &str, payload: &[u8]) -> FileInfo {
    let mut info = new_file_info(name, 2, 2);
    info.volume = volume.to_string();
    info.name = name.to_string();
    info.version_id = version_id.to_string();
    info.size = payload.len() as i64;
    info.mod_time = s3lite_time::Timestamp::from_secs_nanos(1_700_000_000, 0);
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

/// A staged version whose payload lives in a data directory of its own.
pub(super) fn staged_upload(volume: &str, name: &str, version_id: &str, data_dir: &str) -> FileInfo {
    let mut info = inline_upload(volume, name, version_id, b"");
    info.data = None;
    info.data_dir = data_dir.to_string();
    info.size = 4;
    info.parts = vec![ObjectPartInfo { number: 1, size: 4, actual_size: 4, mod_time: info.mod_time, ..Default::default() }];
    info
}

/// A rename inside one volume, from the name an object was staged under to its final name.
pub(super) fn rename_within(volume: &str, from: &str, to: &str) -> RenameMove {
    RenameMove { src: StoragePath::new(volume, from), dst: StoragePath::new(volume, to) }
}

/// True when the directory of this drive holds `name`.
pub(super) fn holds(dir: &UnitDir, name: &str) -> bool {
    std::path::Path::new(&dir.child(name)).exists()
}

pub(super) const VERSION_A: &str = "11111111-1111-4111-8111-111111111111";

pub(super) const DATA_A: &str = "33333333-3333-4333-8333-333333333333";

// ---------------------------------------------------------------------------------------------
// The version a drive is asked to delete or to update: the guards of its path, the metadata it
// cannot use, and the version the object does not have.
// ---------------------------------------------------------------------------------------------

/// An `xl.meta` with the header of this format and content no reader can parse: bit-rot of the metadata itself.
pub(super) const ROTTEN_XL_META: &[u8] = b"XL2 1   not a version at all";

/// The `xl.meta` of the layout that predates the indexed one: a JSON object the drive converts on read. Its object
/// has no data directory of its own, which that layout leaves out entirely.
pub(super) const LEGACY_JSON_XL_META: &[u8] = concat!(
    r#"{"version":"1.0.1","format":"xl","stat":{"size":4,"modTime":"2023-11-14T22:13:20Z"},"#,
    r#""erasure":{"algorithm":"EC:4+2","data":4,"parity":2,"blockSize":4194304,"index":0,"distribution":[0,1,2,3,4,5]}}"#,
).as_bytes();

pub(super) const VERSION_B: &str = "22222222-2222-4222-8222-222222222222";

/// The request of DeleteVersion for the current version of `path`, as the object layer sends it.
pub(super) fn delete_req<'a>(volume: &'a str, path: &'a str, fi: FileInfo) -> DeleteVersionReq<'a> {
    DeleteVersionReq { volume, path, fi, force_del_marker: false, opts: s3lite_types::cmd::DeleteOptions::default() }
}

/// A FileInfo carrying the one user metadata entry UpdateMetadata requires.
pub(super) fn with_user_metadata(name: &str) -> FileInfo {
    let mut info = new_file_info(name, 4, 2);
    info.metadata.insert("X-Amz-Meta-Uid".to_string(), "uid-1".to_string());
    info
}

// ---------------------------------------------------------------------------------------------
// The abandoned data of an object: the data directories and the inline entries that its own
// metadata does not reference.
// ---------------------------------------------------------------------------------------------

/// A uuid-named data directory of an object that none of its versions refers to.
pub(super) const STRAY_DIR: &str = "44444444-4444-4444-8444-444444444444";

/// An inline data entry of an object that none of its versions refers to.
pub(super) const STALE_INLINE_DIR: &str = "55555555-5555-5555-8555-555555555555";

/// The `xl.meta` of an object holding one inline version, plus an inline data entry no version of it names.
pub(super) fn meta_with_stale_inline(drive: &XlStorage, payload: &[u8]) -> Vec<u8> {
    let mut xl = XlMetaV2::with_settings(drive.host.xl_meta_settings());
    xl.add_version(inline_upload("photos", "obj", VERSION_A, payload)).unwrap();
    xl.data.replace(STALE_INLINE_DIR, b"leftover");
    xl.append_to(vec![]).unwrap()
}

/// A host whose `format.json` migration hook answers like the erasure layer of a server that cannot read the file.
pub(super) struct FaultyMigrateHost {
    pub(super) bus: crate::host::TraceBus,
    pub(super) os: OsMetrics,
    pub(super) code: i32,
}

impl XlStorageHost for FaultyMigrateHost {
    fn is_cicd(&self) -> bool {
        true
    }
    fn trace(&self) -> crate::host::TraceBus {
        self.bus.clone()
    }
    fn os_metrics(&self) -> &OsMetrics {
        &self.os
    }
    fn format_migrate(&self, _export: &str, _sys_dirs: &SysDirs) -> crate::prelude::Result<(Vec<u8>, std::fs::Metadata)> {
        Err(errno(self.code))
    }
}
