//! The system directory name of a drive is a deployment setting (`SysDirs`): the default is `.s3lite.sys`, the upstream
//! name `.minio.sys` opens a volume created by that server, and a volume formatted under the other name is refused instead of
//! being formatted anew (nothing is written, moved or deleted on such a drive).
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_types::cmd::new_endpoint;
use s3lite_xl_storage::cmd::{new_xl_storage, OsMetrics};
use s3lite_xl_storage::host::{DefaultXlStorageHost, TraceBus, XlStorageHost};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const FORMAT: &str = concat!(
    r#"{"version":"1","format":"xl","id":"d","#,
    r#""xl":{"version":"3","this":"disk-a","sets":[["disk-a"]],"distributionAlgo":"SIPMOD+PARITY"}}"#
);

struct TmpDir(PathBuf);
impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn drive_dir(tag: &str) -> TmpDir {
    TmpDir(std::env::temp_dir().join(format!("s3lite-xl-sysdir-{}-{}", tag, std::process::id())))
}

// The default host in CI mode (a drive on the root filesystem of the test machine is accepted).
struct CiOnly(DefaultXlStorageHost);
#[async_trait::async_trait]
impl XlStorageHost for CiOnly {
    fn is_cicd(&self) -> bool {
        true
    }
    fn trace(&self) -> TraceBus {
        self.0.trace()
    }
    fn os_metrics(&self) -> &OsMetrics {
        self.0.os_metrics()
    }
}

fn host() -> Arc<dyn XlStorageHost> {
    Arc::new(CiOnly(DefaultXlStorageHost::new()))
}

fn open(directory: &Path, sys_dirs: &SysDirs) -> anyhow::Result<Arc<s3lite_xl_storage::cmd::XlStorage>> {
    let mut endpoint = new_endpoint(directory.to_str().unwrap()).unwrap();
    (endpoint.pool_idx, endpoint.set_idx, endpoint.disk_idx) = (0, 0, 0);
    new_xl_storage(endpoint, false, host(), sys_dirs.clone())
}

fn write_format(directory: &Path, sys: &str) {
    std::fs::create_dir_all(directory.join(sys)).unwrap();
    std::fs::write(directory.join(sys).join("format.json"), FORMAT).unwrap();
}

const LAYOUT: [&str; 5] = ["tmp", "tmp/.trash", "multipart", "config", "buckets"];

#[test]
fn a_new_drive_gets_the_default_system_directory() {
    let directory = drive_dir("default");
    open(&directory.0, &SysDirs::standard()).unwrap();
    for sub in LAYOUT {
        assert!(directory.0.join(".s3lite.sys").join(sub).is_dir(), "{sub} below .s3lite.sys");
    }
    assert!(!directory.0.join(".minio.sys").exists(), "no legacy name is created on a new drive");
}

#[test]
fn the_override_creates_and_reopens_a_volume_under_the_legacy_name() {
    let directory = drive_dir("legacy");
    let sys = SysDirs::new(".minio.sys").unwrap();
    open(&directory.0, &sys).unwrap();
    for sub in LAYOUT {
        assert!(directory.0.join(".minio.sys").join(sub).is_dir(), "{sub} below .minio.sys");
    }
    assert!(!directory.0.join(".s3lite.sys").exists());

    write_format(&directory.0, ".minio.sys");
    let xl = open(&directory.0, &sys).unwrap();
    assert_eq!(xl.get_disk_id().unwrap(), "disk-a", "the volume is opened with its existing format");
    assert_eq!(std::fs::read_to_string(directory.0.join(".minio.sys/format.json")).unwrap(), FORMAT);
}

#[test]
fn an_existing_legacy_volume_is_refused_without_the_override_and_left_alone() {
    let directory = drive_dir("foreign");
    write_format(&directory.0, ".minio.sys");
    std::fs::create_dir_all(directory.0.join("photos")).unwrap();
    std::fs::write(directory.0.join("photos/xl.meta"), b"object").unwrap();

    let error = open(&directory.0, &SysDirs::standard()).err().expect("the default name must not format over the old volume");
    let message = error.to_string();
    assert!(message.contains("S3LITE_SYS_DIR=.minio.sys") && message.contains("nothing was changed"), "{message}");

    assert!(!directory.0.join(".s3lite.sys").exists(), "no new system directory is created next to the old one");
    assert_eq!(std::fs::read_to_string(directory.0.join(".minio.sys/format.json")).unwrap(), FORMAT);
    assert_eq!(std::fs::read(directory.0.join("photos/xl.meta")).unwrap(), b"object", "bucket data is untouched");

    let xl = open(&directory.0, &SysDirs::new(".minio.sys").unwrap()).expect("the override opens the volume");
    assert_eq!(xl.get_disk_id().unwrap(), "disk-a");
}

#[test]
fn an_s3lite_volume_is_refused_when_the_server_is_set_to_the_legacy_name() {
    let directory = drive_dir("reverse");
    write_format(&directory.0, ".s3lite.sys");
    let error = open(&directory.0, &SysDirs::new(".minio.sys").unwrap()).err().expect("refused");
    assert!(error.to_string().contains("S3LITE_SYS_DIR=.s3lite.sys"), "{error}");
    assert!(!directory.0.join(".minio.sys").exists());
}
