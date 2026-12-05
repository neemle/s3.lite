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

#[tokio::test(start_paused = true)]
async fn a_drive_that_goes_offline_refuses_calls_until_its_probe_succeeds_again() {
    let fixture = fixture("offline", 30_000, false);
    let disk = fixture.disk.clone();
    disk.go_offline("probe", anyhow!("it hung"));
    disk.go_offline("probe", anyhow!("a second report changes nothing"));
    assert!(disk.health.is_faulty());
    assert_eq!(disk.health.waiting.load(Ordering::SeqCst), 1, "the offline drive counts as waiting once");
    let error = disk.begin(&Ctx::background(), StorageMetric::ListVols, &[]).err().expect("refused");
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");

    tokio::time::sleep(Duration::from_secs(6)).await;
    assert!(!disk.health.is_faulty(), "the probe wrote, read and deleted its file: the drive is back");
    assert_eq!(disk.health.waiting.load(Ordering::SeqCst), 0);
    assert!(!tmp_dir(&fixture).join("probe").exists(), "the probe file is deleted again");
}

#[tokio::test(start_paused = true)]
async fn an_offline_drive_stays_offline_while_its_probe_fails() {
    let fixture = fixture("probefail", 30_000, false);
    let disk = fixture.disk.clone();
    // The temporary volume is a file: nothing can be written below it.
    std::fs::remove_dir_all(tmp_dir(&fixture)).unwrap();
    std::fs::write(tmp_dir(&fixture), b"in the way").unwrap();
    assert!(!disk.probe_write_read_delete("probe").await);
    disk.go_offline("probe", anyhow!("it hung"));
    tokio::time::sleep(Duration::from_secs(11)).await;
    assert!(disk.health.is_faulty(), "two probes failed");

    std::fs::remove_file(tmp_dir(&fixture)).unwrap();
    std::fs::create_dir_all(tmp_dir(&fixture)).unwrap();
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(!disk.health.is_faulty(), "the next probe succeeded");
}

#[tokio::test(start_paused = true)]
async fn an_incomplete_probe_read_cannot_confirm_the_drive_is_back() {
    let fixture = fixture("shortprobe", 30_000, false);
    let probe_path = tmp_dir(&fixture).join("probe");
    let (sender, _receiver) = tokio::sync::mpsc::channel(1);
    let done = tokio_util::sync::CancellationToken::new().drop_guard();
    let truncate_at_read = {
        let probe_path = probe_path.clone();
        Arc::new(move |event: &admin_types::TraceInfo| {
            if event.func_name == "os.OpenFileR" && probe_path.to_str() == Some(event.path.as_str()) {
                // The read has opened the file and will measure its size next.
                std::fs::OpenOptions::new().write(true).open(&probe_path).unwrap().set_len(1).unwrap();
            }
            false
        })
    };
    let bus = fixture.disk.storage.host.trace();
    bus.subscribe(admin_types::TRACE_OS, sender, done.token().clone(), Some(truncate_at_read)).unwrap();

    assert!(!fixture.disk.probe_write_read_delete("probe").await);
    assert_eq!(std::fs::metadata(probe_path).unwrap().len(), 1);
}

#[tokio::test]
async fn a_probe_unlinked_during_its_write_does_not_take_a_healthy_drive_offline() {
    let fixture = fixture("probe-unlinked", 30_000, false);
    let probe_path = tmp_dir(&fixture).join("probe");
    let (sender, _receiver) = tokio::sync::mpsc::channel(1);
    let done = tokio_util::sync::CancellationToken::new().drop_guard();
    let remove_open_probe = {
        let probe_path = probe_path.clone();
        Arc::new(move |event: &admin_types::TraceInfo| {
            if event.func_name == "os.OpenFileW" && probe_path.to_str() == Some(event.path.as_str()) {
                std::fs::remove_file(&probe_path).unwrap();
            }
            false
        })
    };
    let bus = fixture.disk.storage.host.trace();
    bus.subscribe(admin_types::TRACE_OS, sender, done.token().clone(), Some(remove_open_probe)).unwrap();

    fixture.disk.probe_write_read("probe").await;
    assert!(!probe_path.exists());
    assert!(!fixture.disk.health.is_faulty());
}

#[tokio::test(start_paused = true)]
async fn closing_the_drive_ends_the_probes_of_an_offline_drive() {
    let fixture = fixture("closeoffline", 30_000, false);
    let disk = fixture.disk.clone();
    disk.go_offline("probe", anyhow!("it hung"));
    disk.disk_ctx.cancel();
    tokio::time::sleep(Duration::from_secs(20)).await;
    assert!(disk.health.is_faulty(), "nobody probes a closed drive");
}

#[tokio::test(start_paused = true)]
async fn a_check_is_skipped_for_a_faulty_drive_and_after_a_recent_success() {
    let fixture = fixture("skip", 30_000, false);
    let disk = fixture.disk.clone();
    let started = tokio::time::Instant::now();
    disk.monitor_tick("probe", Duration::from_secs(3600)).await;
    assert_eq!(started.elapsed(), Duration::ZERO, "a success within the window: no check, no jitter wait");
    disk.health.faulty.store(true, Ordering::SeqCst);
    disk.monitor_tick("probe", Duration::ZERO).await;
    assert_eq!(started.elapsed(), Duration::ZERO, "a faulty drive is the business of its own monitor");
}

#[tokio::test(start_paused = true)]
async fn a_check_of_a_healthy_drive_writes_and_reads_the_probe_file_and_keeps_it_online() {
    let fixture = fixture("check", 30_000, false);
    let disk = fixture.disk.clone();
    std::thread::sleep(Duration::from_millis(3));
    let started = tokio::time::Instant::now();
    disk.monitor_tick("probe", Duration::ZERO).await;
    assert!(started.elapsed() < Duration::from_secs(1), "the checks of drives are staggered by less than a second");
    assert!(!disk.health.is_faulty());
    assert_eq!(std::fs::read(tmp_dir(&fixture).join("probe")).unwrap().len(), 2049);
}

#[tokio::test(start_paused = true)]
async fn a_failing_write_of_the_probe_is_no_reason_to_go_offline_unless_the_drive_fails() {
    let fixture = fixture("probewrite", 30_000, false);
    let disk = fixture.disk.clone();
    std::fs::remove_dir_all(tmp_dir(&fixture)).unwrap();
    std::fs::write(tmp_dir(&fixture), b"in the way").unwrap();
    disk.probe_write_read("probe").await;
    assert!(!disk.health.is_faulty(), "a refused write that is no I/O error is not a failing drive");

    let io_error: Error = std::io::Error::from_raw_os_error(libc::EIO).into();
    disk.offline_if_faulty("probe", "read", io_error);
    assert!(disk.health.is_faulty(), "an I/O error of the probe takes the drive offline");
}

#[tokio::test(start_paused = true)]
async fn a_probe_that_outlasts_the_drive_deadline_takes_the_drive_offline() {
    let fixture = fixture("watchdog", 10, false);
    let disk = fixture.disk.clone();
    let hung = disk.disk_ctx.child();
    disk.spawn_offline_watchdog(hung, "probe");
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(disk.health.is_faulty());

    // Another wrapper on the same drive: a probe that finishes in time disarms its watchdog.
    let healthy = new_xl_storage_disk_id_check(fixture.disk.storage.clone(), false);
    let finished = healthy.disk_ctx.child();
    healthy.spawn_offline_watchdog(finished.clone(), "probe");
    finished.cancel();
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!healthy.health.is_faulty());
}

#[tokio::test(start_paused = true)]
async fn the_monitor_of_a_drive_checks_it_while_it_is_open_and_stops_with_it() {
    let fixture = fixture("monitor", 5, true);
    let disk = fixture.disk.clone();
    std::thread::sleep(Duration::from_millis(10));
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(!disk.health.is_faulty());
    let probes = std::fs::read_dir(tmp_dir(&fixture)).unwrap().filter(|entry| entry.as_ref().is_ok_and(|entry| entry.file_name().len() == 36)).count();
    assert_eq!(probes, 1, "the monitor wrote its probe file");
    disk.disk_ctx.cancel();
    tokio::time::sleep(Duration::from_secs(5)).await;
}

#[test]
fn the_check_windows_shrink_with_the_drive_deadline() {
    let seconds = Duration::from_secs;
    assert_eq!(clamp_to_timeout(seconds(15), seconds(30)), seconds(15), "a long deadline leaves the window alone");
    assert_eq!(clamp_to_timeout(seconds(15), seconds(10)), seconds(9), "a short one takes a second off itself");
    assert_eq!(clamp_to_timeout(seconds(5), seconds(1)), seconds(1), "but never to nothing");
    assert_eq!(clamp_to_timeout(seconds(5), Duration::from_millis(1)), Duration::from_millis(1));
}

#[tokio::test]
async fn errors_are_counted_as_availability_or_timeout_errors_by_what_they_are() {
    let fixture = fixture("errors", 30_000, false);
    let disk = fixture.disk.clone();
    let counted = |error: Error| {
        disk.update_storage_metrics(StorageMetric::ReadAll, &[])(0, Some(&error));
        (disk.total_errs_availability.load(Ordering::SeqCst), disk.total_errs_timeout.load(Ordering::SeqCst))
    };
    assert_eq!(counted(StorageError::FileNotFound.into()), (0, 0), "a missing file is no sign of a bad drive");
    assert_eq!(counted(StorageError::FaultyDisk.into()), (1, 0));
    assert_eq!(counted(StorageError::FaultyRemoteDisk.into()), (2, 0));
    assert_eq!(counted(anyhow!("context deadline exceeded")), (3, 1));
    disk.update_storage_metrics(StorageMetric::ReadAll, &[])(0, None);
    assert_eq!(disk.api_calls[StorageMetric::ReadAll as usize].load(Ordering::SeqCst), 5);
}

#[test]
fn metric_names_follow_the_order_of_the_metrics() {
    assert_eq!(STORAGE_METRIC_NAMES.len(), STORAGE_METRIC_COUNT);
    assert_eq!(StorageMetric::MakeVolBulk.name(), "MakeVolBulk");
    assert_eq!(StorageMetric::ReadXL.name(), "ReadXL");
    assert_eq!(StorageMetric::DeleteAbandonedParts.name(), "DeleteAbandonedParts");
    assert_eq!(StorageMetric::ReadParts.name(), "ReadParts");
    assert_eq!(StorageMetric::ReadParts as usize, STORAGE_METRIC_COUNT - 1);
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

#[test]
fn readers_and_writers_of_a_tracked_call_mark_the_drive_alive_on_progress_only() {
    use std::io::{Read, Write};

    let tracker = Arc::new(HealthDiskCtxValue::new());
    let tracked = Ctx::background().with_value(tracker.clone());
    let plain = Ctx::background();

    let read = |ctx: &Ctx, answer: Answer| {
        let _amount = disk_health_reader(ctx, DriveReader { answer }).read(&mut [0u8; 4]).unwrap();
    };
    assert!(marked(&tracker, &|| read(&tracked, Answer::Bytes)));
    assert!(!marked(&tracker, &|| read(&tracked, Answer::Short)), "the end of the file is no progress");
    assert!(!marked(&tracker, &|| read(&plain, Answer::Bytes)), "a call of a drive nobody tracks marks nothing");

    let full_write = |ctx: &Ctx| disk_health_writer(ctx, DriveWriter { answer: Answer::Bytes }).write_all(b"data").unwrap();
    assert!(marked(&tracker, &|| { full_write(&tracked); }));
    assert!(!marked(&tracker, &|| {
        let _amount = disk_health_writer(&tracked, DriveWriter { answer: Answer::Short }).write(b"data").unwrap();
    }), "a short write is no progress");
    assert!(!marked(&tracker, &|| { full_write(&plain); }), "a call of a drive nobody tracks marks nothing");
    disk_health_writer(&tracked, DriveWriter { answer: Answer::Bytes }).flush().unwrap();
}

#[test]
fn a_failed_tracked_read_or_write_propagates_the_error_without_marking_the_drive_alive() {
    use std::io::{Read, Write};

    let tracker = Arc::new(HealthDiskCtxValue::new());
    let tracked = Ctx::background().with_value(tracker.clone());
    assert!(!marked(&tracker, &|| {
        let error = disk_health_reader(&tracked, DriveReader { answer: Answer::Failure }).read(&mut [0u8; 4]).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe);
    }), "a read that never returned a byte is no sign of life");
    assert!(!marked(&tracker, &|| {
        let error = disk_health_writer(&tracked, DriveWriter { answer: Answer::Failure }).write(b"data").unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe);
    }), "a write that never returned a byte is no sign of life");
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

#[test]
fn a_health_check_that_is_ok_or_ends_at_the_end_of_the_file_marks_the_drive_alive() {
    let tracker = Arc::new(HealthDiskCtxValue::new());
    let tracked = Ctx::background().with_value(tracker.clone());
    let plain = Ctx::background();
    assert!(marked(&tracker, &|| disk_health_check_ok(&tracked, None)));
    let end: Error = std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into();
    assert!(marked(&tracker, &|| disk_health_check_ok(&tracked, Some(&end))));
    assert!(!marked(&tracker, &|| disk_health_check_ok(&tracked, Some(&anyhow!("a failure")))));
    assert!(!marked(&tracker, &|| disk_health_check_ok(&plain, None)));
}
