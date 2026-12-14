//! The health monitor of a drive: a probe that meets an I/O error takes the drive offline, a probe that succeeds
//! brings it back.
use crate::fixture::{Drive, ctx, open};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_xl_storage::cmd::OsMetrics;
use s3lite_xl_storage::host::{DefaultXlStorageHost, OsCall, TraceBus, XlStorageHost};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// A host with a short drive deadline whose look at an opened file (the read of the probe) fails on cue.
struct Sick {
    base: DefaultXlStorageHost,
    failing: AtomicBool,
}

impl XlStorageHost for Sick {
    fn is_cicd(&self) -> bool {
        true
    }
    fn trace(&self) -> TraceBus {
        self.base.trace()
    }
    fn os_metrics(&self) -> &OsMetrics {
        self.base.os_metrics()
    }
    fn drive_max_timeout(&self) -> Duration {
        Duration::from_millis(200)
    }
    fn drive_active_monitoring(&self) -> bool {
        true
    }
    fn os_fault(&self, call: OsCall, _path: &str) -> Option<std::io::Error> {
        let fails = call == OsCall::Fstat && self.failing.load(Ordering::SeqCst);
        fails.then(|| std::io::Error::from_raw_os_error(libc::EIO))
    }
}

async fn offline(drive: &Drive) -> bool {
    let listed = drive.api().list_vols(&ctx()).await;
    listed.is_err_and(|error| s3lite_errkit::has(&error, &StorageError::FaultyDisk))
}

/// Whether the drive gets to be offline (`wanted`) or online within a minute. The pause between two looks is longer
/// than the window in which a call that succeeded spares the drive its probe.
async fn becomes(drive: &Drive, wanted: bool) -> bool {
    for _ in 0..75 {
        if offline(drive).await == wanted {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(800)).await;
    }
    false
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sick_drive_goes_offline_until_its_probe_succeeds() {
    let host = Arc::new(Sick { base: DefaultXlStorageHost::new(), failing: AtomicBool::new(false) });
    let drive = open(host.clone(), true);
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(!offline(&drive).await, "a sound drive stays online under its monitor");

    host.failing.store(true, Ordering::SeqCst);
    assert!(becomes(&drive, true).await, "a probe that meets an I/O error takes the drive offline");
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert!(offline(&drive).await, "the probe keeps failing: still offline");
    host.failing.store(false, Ordering::SeqCst);
    assert!(becomes(&drive, false).await, "back after a probe that succeeds");
    drive.api().close().unwrap();
    tokio::time::sleep(Duration::from_secs(6)).await;
}

/// A host that monitors its drives with the usual deadline.
struct Monitored(DefaultXlStorageHost);

impl XlStorageHost for Monitored {
    fn is_cicd(&self) -> bool {
        true
    }
    fn trace(&self) -> TraceBus {
        self.0.trace()
    }
    fn os_metrics(&self) -> &OsMetrics {
        self.0.os_metrics()
    }
    fn drive_active_monitoring(&self) -> bool {
        true
    }
}

#[tokio::test]
async fn a_monitored_drive_with_the_usual_deadline_serves_calls() {
    let drive = open(Arc::new(Monitored(DefaultXlStorageHost::new())), true);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(drive.api().list_vols(&ctx()).await.is_ok());
    drive.api().close().unwrap();
}
