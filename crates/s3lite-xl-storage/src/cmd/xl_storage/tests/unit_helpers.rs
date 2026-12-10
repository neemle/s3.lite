use super::*;

pub(super) fn errno(code: i32) -> Error {
    std::io::Error::from_raw_os_error(code).into()
}

pub(super) fn is(err: &Error, want: StorageError) -> bool {
    s3lite_errkit::has(err, &want)
}

/// The error of a call whose answer is not `Debug` (the plan of a rename borrows the rename itself).
pub(super) fn err_of<T, E>(result: Result<T, E>) -> E {
    match result {
        Ok(_) => panic!("the call was expected to fail"),
        Err(error) => error,
    }
}

/// The errno an error carries, for the errors that pass through unchanged.
pub(super) fn carried_errno(err: &Error) -> Option<i32> {
    s3lite_errkit::find::<_, std::io::Error>(err).and_then(std::io::Error::raw_os_error)
}

/// A mapping from an OS error to what the drive reports, as a table: (errno, the storage error, None when the error
/// passes through unchanged).
pub(super) fn assert_mapping(name: &str, map: impl Fn(Error) -> Error, table: &[(i32, Option<StorageError>)]) {
    for (code, want) in table {
        let got = map(errno(*code));
        match want {
            Some(want) => assert!(is(&got, want.clone()), "{name}: errno {code} gave {got:#}, wanted {want:?}"),
            None => assert_eq!(carried_errno(&got), Some(*code), "{name}: errno {code} must pass through, got {got:#}"),
        }
    }
}

pub(super) fn strict_unit_version(version_id: &str, data_dir: &str, seconds: i64) -> FileInfo {
    let mut info = new_file_info("object", 2, 2);
    info.volume = "bucket".to_string();
    info.name = "object".to_string();
    info.version_id = version_id.to_string();
    info.data_dir = data_dir.to_string();
    info.mod_time = s3lite_time::Timestamp::from_secs_nanos(seconds, 0);
    info.size = 10;
    info.erasure.index = 1;
    info.parts = vec![ObjectPartInfo {
        number: 1,
        size: 10,
        actual_size: 10,
        mod_time: info.mod_time,
        ..Default::default()
    }];
    info
}

pub(super) struct PlainHost {
    pub(super) bus: crate::host::TraceBus,
    pub(super) os: OsMetrics,
}

impl XlStorageHost for PlainHost {
    fn is_cicd(&self) -> bool {
        true
    }
    fn trace(&self) -> crate::host::TraceBus {
        self.bus.clone()
    }
    fn os_metrics(&self) -> &OsMetrics {
        &self.os
    }
}

pub(super) fn unopened_drive() -> XlStorage {
    let host = Arc::new(PlainHost { bus: s3lite_kernel::domain::kernel::pubsub::new(8), os: OsMetrics::default() });
    let endpoint = new_endpoint("/drive").unwrap();
    format_xl::new_xl_storage_unset(&endpoint, host, SysDirs::new(".s3lite.sys").unwrap(), Ctx::background().child())
}

/// A directory this test makes for itself, taken away again when the test ends.
pub(super) struct UnitDir {
    pub(super) path: std::path::PathBuf,
}

impl UnitDir {
    pub(super) fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!("s3lite-xl-unit-dir-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    pub(super) fn path(&self) -> String {
        self.path.to_str().unwrap().to_string()
    }

    pub(super) fn child(&self, name: &str) -> String {
        self.path.join(name).to_str().unwrap().to_string()
    }
}

impl Drop for UnitDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

// ---------------------------------------------------------------------------------------------
// What format.json decides about a drive: the drive that opens a directory, the disk ID it reads,
// its place in the set, and the DiskInfo it reports while it heals.
// ---------------------------------------------------------------------------------------------
