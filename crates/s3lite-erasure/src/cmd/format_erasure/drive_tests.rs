use super::*;
use crate::drive_tests::MemoryDrive;
use crate::env::DefaultEngineHost;
use crate::env::{EngineHost, StorageOpts};
use crate::prelude::Result;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::cmd::{Endpoint, Endpoints};
use s3lite_types::domain::types::{
    erasure_errors::ErasureError, format_meta::FORMAT_CONFIG_FILE, typed_errors::RequestError,
};
use std::sync::{Arc, atomic::Ordering};

fn drive(name: &str) -> MemoryDrive {
    let mut drive = MemoryDrive::default();
    drive.name = name.to_owned();
    drive
}

#[tokio::test]
async fn reports_drive_access_errors_and_cleans_up_after_a_failed_format_rename() {
    let host = DefaultEngineHost;
    let dirs = host.sys_dirs();
    let mut drive = drive("/data/read-only");
    drive.read_error = Some(StorageError::FileAccessDenied);
    drive.rename_error = Some(StorageError::DiskFull);
    let drive = Arc::new(drive);
    let disk: Arc<dyn StorageAPI> = drive.clone();
    let (formats, errors) = load_format_erasure_all(&[Some(disk.clone())], false, &dirs).await;
    assert!(formats[0].is_none());
    assert!(s3lite_errkit::has(
        errors[0].as_ref().unwrap(),
        &StorageError::FileAccessDenied
    ));

    let replacement = new_format_erasure_v3(1, 1);
    let error = save_format_erasure(&disk, &replacement, "", &host).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::DiskFull));
    tokio::time::timeout(std::time::Duration::from_secs(5), drive.deleted.notified())
        .await
        .unwrap();
    assert!(drive.files.lock().unwrap().is_empty());
    assert_eq!(disk.get_disk_id().unwrap(), "");
}

struct DriveFactory;

impl EngineHost for DriveFactory {
    fn new_storage_api(&self, endpoint: Endpoint, options: StorageOpts) -> Result<Arc<dyn StorageAPI>> {
        assert!(options.health_check);
        if endpoint.string() == "/data/available" {
            return Ok(Arc::new(drive("/data/available")));
        }
        Err(StorageError::DiskNotFound.into())
    }
}

#[tokio::test]
async fn startup_keeps_the_original_endpoint_order_when_one_drive_fails_to_open() {
    let endpoints = Endpoints(
        ["/data/missing", "/data/available"]
            .map(|s| s3lite_types::cmd::new_endpoint(s).unwrap())
            .to_vec(),
    );
    let options = StorageOpts {
        health_check: true,
        ..Default::default()
    };
    let (disks, errors) = init_storage_disks_with_errors(&endpoints, options, &DriveFactory).await;
    assert!(disks[0].is_none());
    assert!(s3lite_errkit::has(
        errors[0].as_ref().unwrap(),
        &StorageError::DiskNotFound
    ));
    assert_eq!(disks[1].as_ref().unwrap().string(), "/data/available");
    assert!(errors[1].is_none());
    let (disks, errors) = init_storage_disks_with_errors(&endpoints, StorageOpts::default(), &DefaultEngineHost).await;
    assert!(disks.iter().all(Option::is_none));
    assert!(
        errors
            .iter()
            .all(|error| error.as_ref().unwrap().to_string() == "storage adapters are not installed")
    );
}

#[test]
fn healing_formats_a_replacement_and_preserves_the_report_of_the_healthy_drive() {
    let reference = new_format_erasure_v3(1, 4);
    let mut online = reference.duplicate();
    online.info.endpoint = "/data/online".into();
    let formats = [None, Some(online), None, Some(reference.duplicate())];
    let errors = [
        Some(StorageError::UnformattedDisk.into()),
        None,
        Some(StorageError::DiskNotFound.into()),
        None,
    ];
    let (replacements, reports) = new_heal_format_sets(&reference, 1, 4, &formats, &errors);
    let first = replacements[0][0].as_ref().unwrap();
    assert_eq!(first.erasure.this, reference.erasure.sets[0][0]);
    assert_eq!(first.erasure.sets, reference.erasure.sets);
    assert!(replacements[0][1..].iter().all(Option::is_none));
    assert_eq!(reports[0][1].endpoint, "/data/online");
    assert!(reports[0][0].endpoint.is_empty());
    assert!(reports[0][2].endpoint.is_empty());
    assert!(reports[0][3].endpoint.is_empty());
    assert!(!quorum_unformatted_disks(&errors));
    assert!(!should_init_erasure_disks(&errors));
    let fresh = [
        Some(StorageError::UnformattedDisk.into()),
        Some(StorageError::UnformattedDisk.into()),
    ];
    assert!(quorum_unformatted_disks(&fresh));
    assert!(should_init_erasure_disks(&fresh));
}

#[test]
fn a_report_is_taken_only_from_a_drive_that_loaded_without_an_error() {
    let reference = new_format_erasure_v3(1, 2);
    let mut loaded = reference.duplicate();
    loaded.info.endpoint = "/data/loaded".into();
    let mut failed = reference.duplicate();
    failed.info.endpoint = "/data/failed".into();
    let formats = [Some(loaded), Some(failed)];
    let errors = [None, Some(StorageError::FaultyDisk.into())];
    let (_, reports) = new_heal_format_sets(&reference, 1, 2, &formats, &errors);
    assert_eq!(reports[0][0].endpoint, "/data/loaded");
    assert!(reports[0][1].endpoint.is_empty());
}

/// Formats with a fixed parity. [`init_format_erasure`] takes it from the storage class variable, which another test of
/// this binary overrides for the whole process; a test that is not about the variable must not read it.
async fn init_format_on_single_drive_sets(
    ctx: &Ctx,
    disks: &[Option<Arc<dyn StorageAPI>>],
    layout: &FormatLayout<'_>,
    dirs: &SysDirs,
) -> Result<super::FormatErasureV3> {
    super::format_erasure_quorum::init_format_with_parity(ctx, disks, layout, dirs, |_| Ok(0)).await
}

#[tokio::test]
async fn a_format_written_on_the_drives_can_be_loaded_for_startup_or_healing() {
    let ctx = Ctx::background();
    let dirs = SysDirs::standard();
    let drive = Arc::new(drive("/data/first"));
    let second = Arc::new(MemoryDrive::default());
    let disks: Vec<Option<Arc<dyn StorageAPI>>> = vec![Some(drive.clone()), Some(second.clone())];
    let layout = FormatLayout {
        set_count: 2,
        set_drive_count: 1,
        deployment_id: "cluster",
    };
    let reference = init_format_on_single_drive_sets(&ctx, &disks, &layout, &dirs).await.unwrap();
    assert_eq!(reference.drives(), 2);
    assert_eq!(reference.format_meta_v1.id, "cluster");
    assert!(reference.erasure.this.is_empty());
    for (position, disk) in disks.iter().flatten().enumerate() {
        let bytes = disk
            .read_all(&ctx, dirs.meta().into(), FORMAT_CONFIG_FILE.into())
            .await
            .unwrap();
        assert_eq!(format_get_backend_erasure_version(&bytes).unwrap(), "3");
        assert_eq!(disk.get_disk_id().unwrap(), reference.erasure.sets[position][0]);
        let mut loaded = load_format_erasure(disk, false, &dirs).await.unwrap();
        format_erasure_v3_check(&reference, &loaded).unwrap();
        loaded.info.endpoint = disk.string();
        assert!(loaded.duplicate().info.endpoint.is_empty());
    }

    drive.set_disk_id("unset");
    let (formats, errors) = load_format_erasure_all(&[disks[0].clone(), None], true, &dirs).await;
    assert_eq!(formats[0].as_ref().unwrap().info.endpoint, "/data/first");
    assert_eq!(drive.get_disk_id().unwrap(), "unset");
    assert!(formats[1].is_none());
    assert!(s3lite_errkit::has(
        errors[1].as_ref().unwrap(),
        &StorageError::DiskNotFound
    ));
    let (formats, errors) = load_format_erasure_all(&disks, false, &dirs).await;
    assert!(errors.iter().all(Option::is_none));
    assert_eq!(drive.get_disk_id().unwrap(), reference.erasure.sets[0][0]);
    check_format_erasure_values(&formats, &disks, 1).unwrap();

    close_storage_disks(&disks);
    assert!(drive.closed.load(Ordering::SeqCst));
    assert!(second.closed.load(Ordering::SeqCst));
}

#[tokio::test]
async fn format_initialization_rejects_missing_drives_and_propagates_write_failures() {
    let ctx = Ctx::background();
    let dirs = SysDirs::standard();
    let layout = FormatLayout {
        set_count: 1,
        set_drive_count: 1,
        deployment_id: "",
    };
    let error = init_format_erasure(&ctx, &[None], &layout, &dirs).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::DiskNotFound));
    let error = init_format_erasure(&ctx, &[], &layout, &dirs).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument));
    let empty = FormatLayout {
        set_drive_count: 0,
        ..layout
    };
    let error = init_format_erasure(&ctx, &[], &empty, &dirs).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument));
    let mut failing = drive("/data/full");
    failing.write_error = Some(StorageError::DiskFull);
    let error = init_format_on_single_drive_sets(&ctx, &[Some(Arc::new(failing))], &layout, &dirs)
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::DiskFull));
}

#[tokio::test]
async fn invalid_storage_class_stops_startup_before_format_files_are_written() {
    use crate::internal::config::storageclass;

    fn invalid_parity(drive_count: usize) -> Result<usize> {
        storageclass::validate_both_parities(3, 1, drive_count as i32)?;
        Ok(3)
    }

    let disk = Arc::new(MemoryDrive::default());
    let disks: Vec<Option<Arc<dyn StorageAPI>>> = vec![Some(disk.clone()); 4];
    let layout = FormatLayout {
        set_count: 1,
        set_drive_count: 4,
        deployment_id: "",
    };
    let error = super::format_erasure_quorum::init_format_with_parity(
        &Ctx::background(),
        &disks,
        &layout,
        &SysDirs::standard(),
        invalid_parity,
    )
    .await
    .unwrap_err();
    assert!(error.to_string().contains("Standard storage class parity 3"));
    assert!(disk.files.lock().unwrap().is_empty());
}

#[tokio::test]
async fn empty_and_damaged_format_files_are_distinguished() {
    let ctx = Ctx::background();
    let dirs = SysDirs::standard();
    let disk: Arc<dyn StorageAPI> = Arc::new(drive("/data/unformatted"));
    let error = load_format_erasure(&disk, false, &dirs).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::UnformattedDisk));
    let (formats, errors) = load_format_erasure_all(&[Some(disk.clone())], false, &dirs).await;
    assert!(formats[0].is_none());
    assert!(should_init_erasure_disks(&errors));
    assert!(quorum_unformatted_disks(&errors));
    disk.write_all(&ctx, dirs.meta().into(), FORMAT_CONFIG_FILE.into(), b"{".to_vec())
        .await
        .unwrap();
    let (_, errors) = load_format_erasure_all(&[Some(disk)], false, &dirs).await;
    assert!(!should_init_erasure_disks(&errors));
    assert!(!quorum_unformatted_disks(&errors));
}

#[tokio::test]
async fn a_replacement_format_is_saved_before_its_heal_tracker() {
    let host = DefaultEngineHost;
    let disk: Arc<dyn StorageAPI> = Arc::new(drive("/data/replacement"));
    let mut format = new_format_erasure_v3(1, 1);
    format.erasure.this = format.erasure.sets[0][0].clone();
    save_format_erasure(&disk, &format, "", &host).await.unwrap();
    let error = save_format_erasure(&disk, &format, "heal-id", &host).await.unwrap_err();
    assert_eq!(error.to_string(), "healing tracker store is not installed");
    assert_eq!(disk.get_disk_id().unwrap(), format.erasure.this);
}

#[test]
fn a_format_reference_requires_usable_reports_and_drops_the_drive_identity() {
    let mut format = new_format_erasure_v3(1, 4);
    format.erasure.this = format.erasure.sets[0][2].clone();
    let reports = [Some(format.clone()), None, None, None];
    let error = get_format_erasure_in_quorum(&reports).unwrap_err();
    assert!(s3lite_errkit::has(&error, &ErasureError::ReadQuorum));
    let reports = [Some(format.clone()), None, Some(format.clone()), None];
    let reference = get_format_erasure_in_quorum(&reports).unwrap();
    assert_eq!(reference.erasure.sets, format.erasure.sets);
    assert!(reference.erasure.this.is_empty());
}
