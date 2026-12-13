//! The background health checks of a drive and the pieces of the wrapper that need a drive that fails: going offline,
//! coming back, the watchdog of a hung probe and the health marks of readers and writers. Time is paused where it
//! decides (the checks wait seconds); the files are real.
use crate::cmd::xl_storage_disk_id_check::disk_health::clamp_to_timeout;

use super::super::*;
use anyhow::anyhow;
use crate::admin_types;
use crate::prelude::Error;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use std::sync::Arc;
use std::time::Duration;
use super::*;
use s3lite_ctx::Ctx;
use std::sync::atomic::{AtomicU64, Ordering};

mod offline_probe_and_monitor;
mod detector_probe_jitter;
mod check_windows_and_liveness;

struct UnitHost {
    timeout: AtomicU64,
    bus: crate::host::TraceBus,
    os: OsMetrics,
}

impl XlStorageHost for UnitHost {
    fn is_cicd(&self) -> bool {
        true
    }
    fn drive_max_timeout(&self) -> Duration {
        Duration::from_millis(self.timeout.load(Ordering::SeqCst))
    }
    fn trace(&self) -> crate::host::TraceBus {
        self.bus.clone()
    }
    fn os_metrics(&self) -> &OsMetrics {
        &self.os
    }
}

struct Fixture {
    directory: std::path::PathBuf,
    disk: Arc<XlStorageDiskIDCheck>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.disk.disk_ctx.cancel();
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

fn fixture(tag: &str, timeout_ms: u64, monitored: bool) -> Fixture {
    let directory = std::env::temp_dir().join(format!("s3lite-xl-unit-{tag}-{}", std::process::id()));
    let host = Arc::new(UnitHost {
        timeout: AtomicU64::new(timeout_ms),
        bus: s3lite_kernel::domain::kernel::pubsub::new(8),
        os: OsMetrics::default(),
    });
    let endpoint = new_endpoint(directory.to_str().unwrap()).unwrap();
    let storage = new_xl_storage(endpoint, false, host, SysDirs::new(".s3lite.sys").unwrap()).unwrap();
    Fixture { directory, disk: new_xl_storage_disk_id_check(storage, monitored) }
}

fn tmp_dir(fixture: &Fixture) -> std::path::PathBuf {
    fixture.directory.join(".s3lite.sys/tmp")
}

/// The three answers a drive can give to a read or a write of a tracked call: bytes, no bytes, an error.
enum Answer {
    Bytes,
    Short,
    Failure,
}

struct DriveReader {
    answer: Answer,
}
impl std::io::Read for DriveReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        match self.answer {
            Answer::Bytes => {
                buffer[0] = b'x';
                Ok(1)
            }
            Answer::Short => Ok(0),
            Answer::Failure => Err(std::io::ErrorKind::BrokenPipe.into()),
        }
    }
}

struct DriveWriter {
    answer: Answer,
}
impl std::io::Write for DriveWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        match self.answer {
            Answer::Bytes => Ok(bytes.len()),
            Answer::Short => Ok(1),
            Answer::Failure => Err(std::io::ErrorKind::BrokenPipe.into()),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Runs `action` and tells whether it moved the last-success mark of the tracker.
fn marked(tracker: &HealthDiskCtxValue, action: &dyn Fn()) -> bool {
    let before = tracker.last_success_nanos();
    std::thread::sleep(Duration::from_millis(2));
    action();
    tracker.last_success_nanos() != before
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_file_size_limit_shortens_real_writes_without_marking_drive_success() {
    use std::io::Write;

    const CHILD: &str = "S3LITE_XL_UNIT_TEST_FILE_LIMIT";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "cmd::xl_storage_disk_id_check::tests::a_file_size_limit_shortens_real_writes_without_marking_drive_success", "--nocapture"])
            .env(CHILD, "1")
            .output().unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success() && stdout.contains("1 passed"), "{stdout}\n{}", String::from_utf8_lossy(&output.stderr));
        return;
    }

    struct RestoreLimit(libc::rlimit);
    impl Drop for RestoreLimit {
        fn drop(&mut self) {
            let _ = unsafe { libc::setrlimit(libc::RLIMIT_FSIZE, &self.0) };
        }
    }

    let fixture = fixture("short-file-write", 30_000, false);
    let tracker = Arc::new(HealthDiskCtxValue::new());
    let tracked = Ctx::background().with_value(tracker.clone());
    let complete = fixture.directory.join("complete");
    let restricted = fixture.directory.join("restricted");
    let mut complete_writer = disk_health_writer(&tracked, Box::new(std::fs::File::create(&complete).unwrap()));
    let mut short_writer = disk_health_writer(&tracked, Box::new(std::fs::File::create(&restricted).unwrap()));
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_FSIZE, &mut limit) }, 0);

    let before = tracker.last_success_nanos();
    std::thread::sleep(Duration::from_millis(2));
    assert_eq!(complete_writer.write(b"okay").unwrap(), 4);
    complete_writer.flush().unwrap();
    assert!(tracker.last_success_nanos() > before);
    let before = tracker.last_success_nanos();
    {
        let _restore = RestoreLimit(limit);
        let new_limit = libc::rlimit { rlim_cur: 2, rlim_max: limit.rlim_max };
        assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_FSIZE, &new_limit) }, 0);
        std::thread::sleep(Duration::from_millis(2));
        assert_eq!(short_writer.write(b"four").unwrap(), 2);
        assert_eq!(tracker.last_success_nanos(), before);
    }
    assert_eq!(std::fs::read(complete).unwrap(), b"okay");
    assert_eq!(std::fs::read(restricted).unwrap(), b"fo");

    // With no bytes permitted the kernel reports EFBIG even for an aligned direct write.
    assert_ne!(unsafe { libc::signal(libc::SIGXFSZ, libc::SIG_IGN) }, libc::SIG_ERR);
    let error = {
        let _restore = RestoreLimit(limit);
        let new_limit = libc::rlimit { rlim_cur: 0, rlim_max: limit.rlim_max };
        assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_FSIZE, &new_limit) }, 0);
        fixture.disk.storage.check_o_direct_disk_support("EXT4").unwrap_err()
    };
    let os_error = s3lite_errkit::find::<_, std::io::Error>(&error).unwrap();
    assert_eq!(os_error.raw_os_error(), Some(libc::EFBIG));
}
