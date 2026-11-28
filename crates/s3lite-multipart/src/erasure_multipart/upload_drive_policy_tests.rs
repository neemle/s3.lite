use super::memory_drive_tests::{DriveFault, MemoryDrive};
use super::upload_lifecycle_tests::{BUCKET, OBJECT, erasure_set, upload_body};
use crate::internal::config::storageclass;
use super::super::*;
use s3lite_ports::hubs::runtime::ConfigPublisher;
use s3lite_time::Timestamp;
use std::sync::Arc;

fn set_available_drives(set: &mut ErasureObjects, drives: &[Arc<MemoryDrive>], available: usize) {
    let disks: Vec<_> = drives
        .iter()
        .enumerate()
        .map(|(index, drive)| (index < available).then(|| drive.clone() as Arc<dyn StorageAPI>))
        .collect();
    set.get_disks = Arc::new(move || disks.clone());
}

fn configure_one_parity(set: &mut ErasureObjects, optimization: &str) {
    let mut proposed = storageclass::Config::default();
    proposed.optimize = optimization.into();
    proposed.standard.parity = 1;
    let mut initialized = storageclass::Config::default();
    initialized.update(proposed);
    let config = ConfigPublisher::new(initialized);
    Arc::get_mut(&mut set.deps).unwrap().storage_class = config.view();
}

#[tokio::test]
async fn capacity_and_availability_modes_store_different_parity_during_an_outage() {
    for (mode, count, upgrade) in [("capacity", 1, None), ("availability", 2, Some("1->2"))] {
        let (mut set, drives) = erasure_set();
        configure_one_parity(&mut set, mode);
        set_available_drives(&mut set, &drives, 3);
        let options = ObjectOptions { preserve_e_tag: "original-etag".into(), ..Default::default() };
        let started = set.new_multipart_upload(BUCKET, OBJECT, options).await.unwrap();
        let path = set.get_upload_id_dir(BUCKET, OBJECT, &started.upload_id);
        let info = drives[0].metadata(set.sys().multipart(), &path).unwrap();
        assert_eq!(info.erasure.parity_blocks, count, "{mode}");
        assert_eq!(info.metadata.get(S3LITE_ERASURE_UPGRADED).map(String::as_str), upgrade);
        assert_eq!(info.metadata["etag"], "original-etag");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_unavailable_drive_allows_a_part_but_two_prevent_starting_an_upload() {
    let (mut set, drives) = erasure_set();
    let started = set.new_multipart_upload(BUCKET, OBJECT, ObjectOptions::default()).await.unwrap();
    let upload = UploadRef::new(BUCKET, OBJECT, &started.upload_id);
    set_available_drives(&mut set, &drives, 3);
    let part = set
        .put_object_part(PartRef { upload, part_id: 1 }, &mut upload_body(b"photo"), ObjectOptions::default())
        .await
        .unwrap();
    let page = PartsPage { part_number_marker: 0, max_parts: 10 };
    let listed = set.list_object_parts(upload, page, ObjectOptions::default()).await.unwrap();
    assert_eq!(listed.parts.len(), 1);
    assert_eq!(listed.parts[0].e_tag, part.e_tag);

    set_available_drives(&mut set, &drives, 2);
    let failure = set.new_multipart_upload(BUCKET, OBJECT, ObjectOptions::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&failure).is_some(), "{failure:#}");
}

#[tokio::test]
async fn upload_listing_uses_remote_drives_but_avoids_a_drive_being_healed() {
    for healing in [false, true] {
        let (mut set, _) = erasure_set();
        let mut remote = MemoryDrive::new(0);
        remote.endpoint = new_endpoint("http://peer.invalid:9000/export").unwrap();
        let mut other = MemoryDrive::new(1);
        other.endpoint = new_endpoint("http://other.invalid:9000/export").unwrap();
        other.healing = healing;
        set_available_drives(&mut set, &[Arc::new(remote), Arc::new(other)], 2);
        let mut selected: Vec<_> =
            set.disks_for_upload_listing().await.into_iter().flatten().map(|drive| drive.string()).collect();
        selected.sort();
        let expected = if healing { vec!["multipart-drive-0"] } else { vec!["multipart-drive-0", "multipart-drive-1"] };
        assert_eq!(selected, expected);
    }
}

#[tokio::test]
async fn legacy_upload_listing_reads_the_recorded_start_time() {
    let (set, drives) = erasure_set();
    let ctx = Ctx::background();
    let id = "94d61d8f-5b93-4d15-9eca-a679adea7703";
    let started = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let path = set.get_upload_id_dir(BUCKET, OBJECT, id);
    for device in &drives {
        let metadata = FileInfo { mod_time: started, ..Default::default() };
        device
            .write_metadata(&ctx, BUCKET.into(), StoragePath::new(set.sys().multipart(), &path), metadata)
            .await
            .unwrap();
    }
    let disk: Arc<dyn StorageAPI> = drives[0].clone();
    let uploads = set.upload_infos(&disk, BUCKET, OBJECT, vec![id.into(), id.into()]).await.unwrap();
    assert_eq!(uploads.len(), 1);
    assert_eq!(uploads[0].initiated, started);

    drives[0].set_fault(Some(DriveFault::ReadMetadata(StorageError::FileAccessDenied)));
    let error = set.upload_infos(&disk, BUCKET, OBJECT, vec![id.into()]).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PrefixAccessDenied>(&error).is_some(), "{error:#}");
}

#[tokio::test]
async fn exact_listing_distinguishes_offline_drives_from_directory_access_failure() {
    let (set, drives) = erasure_set();
    for drive in &drives {
        drive.set_fault(Some(DriveFault::ListDirectory(StorageError::DiskNotFound)));
    }
    assert!(set.list_upload_ids(BUCKET, OBJECT).await.unwrap().is_none());
    for drive in &drives {
        drive.set_fault(Some(DriveFault::ListDirectory(StorageError::FileAccessDenied)));
    }
    let error = set.list_upload_ids(BUCKET, OBJECT).await.err().unwrap();
    assert!(s3lite_errkit::find::<_, PrefixAccessDenied>(&error).is_some(), "{error:#}");
}
