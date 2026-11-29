use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::cmd::HealingTracker;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::{DiskInfo, Endpoint, Endpoints, StorageError, new_endpoint};
use s3lite_types::domain::types::format_meta::FORMAT_CONFIG_FILE;
use s3lite_types::domain::types::typed_errors::RequestError;

use super::{
    FormatLayout, check_format_erasure_values, close_storage_disks, format_get_backend_erasure_version,
    init_format_erasure, init_storage_disks_with_errors, load_format_erasure, load_format_erasure_all,
    new_format_erasure_v3, save_format_erasure,
};
use crate::drive_tests::Drive;
use crate::env::{EngineHost, StorageOpts};
use crate::prelude::Result;

#[derive(Default)]
struct TrackerHost {
    trackers: Mutex<Vec<(String, String)>>,
}

#[async_trait::async_trait]
impl EngineHost for TrackerHost {
    async fn save_healing_tracker(&self, _: &Ctx, tracker: &mut HealingTracker) -> Result<()> {
        self.trackers
            .lock()
            .unwrap()
            .push((tracker.id.clone(), tracker.heal_id.clone()));
        Ok(())
    }
}

fn stored_drive(slot: i64) -> Arc<Drive> {
    let mut endpoint = new_endpoint(&format!("/drive/{slot}")).unwrap();
    endpoint.disk_idx = slot;
    let info = DiskInfo {
        endpoint: endpoint.string(),
        ..Default::default()
    };
    Arc::new(Drive {
        endpoint,
        info,
        ..Default::default()
    })
}

#[tokio::test]
async fn formatting_publishes_the_drive_id_before_saving_its_healing_tracker() {
    let drive = stored_drive(0);
    let storage: Arc<dyn StorageAPI> = drive.clone();
    let host = TrackerHost::default();
    let mut format = new_format_erasure_v3(1, 1);
    format.erasure.this = format.erasure.sets[0][0].clone();

    save_format_erasure(&storage, &format, "", &host).await.unwrap();
    assert!(host.trackers.lock().unwrap().is_empty());
    save_format_erasure(&storage, &format, "replacement", &host)
        .await
        .unwrap();
    assert_eq!(
        *host.trackers.lock().unwrap(),
        [(format.erasure.this.clone(), "replacement".into())],
    );
    let dirs = host.sys_dirs();
    let read = load_format_erasure(&storage, false, &dirs).await.unwrap();
    assert_eq!(read.erasure.this, format.erasure.this);
    assert!(read.info.endpoint.is_empty());
    let read = load_format_erasure(&storage, true, &dirs).await.unwrap();
    assert_eq!(read.erasure.sets, format.erasure.sets);
    assert_eq!(read.info.endpoint, drive.endpoint.string());
    let (healing, errors) = load_format_erasure_all(&[Some(storage)], true, &dirs).await;
    assert!(errors[0].is_none());
    assert_eq!(healing[0].as_ref().unwrap().info.endpoint, drive.endpoint.string());
    tokio::task::yield_now().await;
    let files = drive.files.lock().unwrap();
    assert_eq!(files.len(), 1);
    assert!(files.contains_key(&(dirs.meta().into(), FORMAT_CONFIG_FILE.into())));
}

#[tokio::test]
async fn failed_rename_leaves_the_drive_unformatted_and_never_updates_the_tracker() {
    let drive = Arc::new(Drive {
        rename_error: Some(StorageError::FaultyDisk),
        ..Default::default()
    });
    let storage: Arc<dyn StorageAPI> = drive.clone();
    let host = TrackerHost::default();
    let mut format = new_format_erasure_v3(1, 1);
    format.erasure.this = format.erasure.sets[0][0].clone();

    let error = save_format_erasure(&storage, &format, "replacement", &host)
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:?}");
    assert!(drive.get_disk_id().unwrap().is_empty());
    assert!(host.trackers.lock().unwrap().is_empty());
    let error = load_format_erasure(&storage, false, &host.sys_dirs())
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::UnformattedDisk), "{error:?}");
    tokio::task::yield_now().await;
    assert!(
        drive.files.lock().unwrap().is_empty(),
        "a failed rename leaves no temporary format"
    );
}

#[tokio::test]
async fn loading_format_distinguishes_missing_volumes_storage_failures_and_bad_json() {
    let dirs = SysDirs::standard();
    for (fault, expected) in [
        (StorageError::VolumeNotFound, StorageError::UnformattedDisk),
        (StorageError::FaultyDisk, StorageError::FaultyDisk),
    ] {
        let storage: Arc<dyn StorageAPI> = Arc::new(Drive {
            read_error: Some(fault),
            ..Default::default()
        });
        let error = load_format_erasure(&storage, false, &dirs).await.unwrap_err();
        assert!(s3lite_errkit::has(&error, &expected), "{error:?}");
    }
    let storage: Arc<dyn StorageAPI> = Arc::new(Drive::default());
    storage
        .write_all(
            &Ctx::background(),
            dirs.meta().into(),
            FORMAT_CONFIG_FILE.into(),
            b"{".to_vec(),
        )
        .await
        .unwrap();
    let (formats, errors) = load_format_erasure_all(&[Some(storage)], false, &dirs).await;
    assert!(formats[0].is_none());
    let error = errors[0].as_ref().unwrap();
    assert!(!s3lite_errkit::has(error, &StorageError::UnformattedDisk), "{error:?}");
}

#[tokio::test]
async fn initializing_a_deployment_formats_each_slot_with_its_own_disk_id() {
    let ctx = Ctx::background();
    let dirs = SysDirs::standard();
    let configured = "S3LITE_STORAGE_CLASS_STANDARD";
    s3lite_kernel::pkg::envname::override_var(configured, Some("EC:invalid"));
    let _restore = scopeguard::guard(configured, s3lite_kernel::pkg::envname::drop_override);
    let drives: Vec<Option<Arc<dyn StorageAPI>>> = (0..4)
        .map(|slot| Some(stored_drive(slot) as Arc<dyn StorageAPI>))
        .collect();
    let layout = FormatLayout {
        set_count: 1,
        set_drive_count: 4,
        deployment_id: "existing-deployment",
    };

    let error = init_format_erasure(&ctx, &drives, &layout, &dirs).await.unwrap_err();
    assert!(error.to_string().contains("invalid digit"), "{error:#}");
    for drive in drives.iter().flatten() {
        assert!(drive.get_disk_id().unwrap().is_empty());
    }
    s3lite_kernel::pkg::envname::override_var(configured, Some("EC:2"));
    let reference = init_format_erasure(&ctx, &drives, &layout, &dirs).await.unwrap();
    check_deployment_format(&drives, &reference, &layout, &dirs).await;
    check_format_initialization_failures(drives, &layout, &dirs).await;
}

async fn check_deployment_format(
    drives: &[Option<Arc<dyn StorageAPI>>],
    reference: &super::FormatErasureV3,
    layout: &FormatLayout<'_>,
    dirs: &SysDirs,
) {
    let (formats, errors) = load_format_erasure_all(drives, false, dirs).await;
    assert!(errors.iter().all(Option::is_none));
    for (slot, format) in formats.into_iter().enumerate() {
        let format = format.unwrap();
        assert_eq!(format.erasure.this, reference.erasure.sets[0][slot]);
        assert_eq!(format.format_meta_v1.id, "existing-deployment");
        assert_eq!(
            drives[slot].as_ref().unwrap().get_disk_id().unwrap(),
            format.erasure.this
        );
    }

    let empty_deployment = FormatLayout {
        deployment_id: "",
        ..*layout
    };
    let fresh = init_format_erasure(&Ctx::background(), drives, &empty_deployment, dirs)
        .await
        .unwrap();
    assert_ne!(fresh.format_meta_v1.id, reference.format_meta_v1.id);
}

async fn check_format_initialization_failures(
    mut drives: Vec<Option<Arc<dyn StorageAPI>>>,
    layout: &FormatLayout<'_>,
    dirs: &SysDirs,
) {
    let ctx = Ctx::background();
    let unavailable: Arc<dyn StorageAPI> = Arc::new(Drive {
        write_error: Some(StorageError::FaultyDisk),
        ..Default::default()
    });
    drives[0] = None;
    let error = init_format_erasure(&ctx, &drives, layout, dirs).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::DiskNotFound), "{error:?}");
    drives[0] = Some(unavailable);
    let error = init_format_erasure(&ctx, &drives, layout, dirs).await.unwrap_err();
    assert!(
        s3lite_errkit::has(&error, &s3lite_types::domain::types::ErasureError::WriteQuorum),
        "{error:?}"
    );

    for bad_size in [0, 2] {
        let mismatched = FormatLayout {
            set_drive_count: bad_size,
            ..*layout
        };
        let error = init_format_erasure(&ctx, &drives, &mismatched, dirs)
            .await
            .unwrap_err();
        assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "{error:?}");
    }
}

struct DriveHost(Arc<Drive>);

impl EngineHost for DriveHost {
    fn new_storage_api(&self, endpoint: Endpoint, options: StorageOpts) -> Result<Arc<dyn StorageAPI>> {
        assert_eq!(endpoint, self.0.endpoint);
        assert!(options.clean_up);
        Ok(self.0.clone())
    }
}

#[tokio::test]
async fn the_engine_returns_the_drive_from_its_host_and_closes_it_once() {
    let drive = stored_drive(2);
    let endpoints = Endpoints(vec![drive.endpoint.clone()]);
    let options = StorageOpts {
        clean_up: true,
        health_check: false,
    };
    let (mut disks, errors) = init_storage_disks_with_errors(&endpoints, options, &DriveHost(drive.clone())).await;
    assert!(errors[0].is_none());
    let expected: Arc<dyn StorageAPI> = drive.clone();
    assert!(Arc::ptr_eq(disks[0].as_ref().unwrap(), &expected));
    disks.push(None);
    close_storage_disks(&disks);
    assert_eq!(drive.closed.load(Ordering::Relaxed), 1);
}

#[test]
fn invalid_format_and_foreign_layout_errors_identify_the_drive() {
    let drive = stored_drive(2);
    let disks = [Some(drive.clone() as Arc<dyn StorageAPI>)];
    let format = new_format_erasure_v3(1, 2);
    let mut unsupported = format.clone();
    unsupported.format_meta_v1.version = "0".into();

    let error = check_format_erasure_values(&[Some(unsupported)], &disks, 1).unwrap_err();
    assert!(error.to_string().contains("Unsupported version"), "{error:#}");
    assert!(error.to_string().contains(&drive.endpoint.string()), "{error:#}");
    let error = check_format_erasure_values(&[Some(format)], &disks, 1).unwrap_err();
    assert!(error.to_string().contains("another erasure deployment"), "{error:#}");
    assert!(error.to_string().contains(&drive.endpoint.string()), "{error:#}");

    let malformed = br#"{"version":"1","format":"xl","xl":true}"#;
    assert!(format_get_backend_erasure_version(malformed).is_err());
}
