use super::local_drive_tests::DriveDirectory;
use crate::prelude::Arc;
use crate::{ErasureObjects, FileInfo, ObjectLayerDeps, ObjectOptions, XlMetaV2};
use crate::{ObjectPartInfo, StorageAPI, StorageError};
use crate::{XL_STORAGE_FORMAT_FILE, is_err_object_not_found, is_err_read_quorum, new_file_info, new_ns_lock};
use crate::restore_generation_tests::{drive, erasure_set};
use s3lite_ports::ports::object::ObjectRef;
use s3lite_time::Timestamp;
use std::sync::Mutex;

const BUCKET: &str = "reports";
const KEY: &str = "report.csv";

impl DriveDirectory {
    fn store(&self, mut version: FileInfo, drive_index: usize) {
        version.erasure.index = version.erasure.distribution[drive_index];
        let mut metadata = XlMetaV2::default();
        metadata.add_version(version).unwrap();
        let directory = self.0.join(BUCKET).join(KEY);
        std::fs::create_dir(&directory).unwrap();
        std::fs::write(
            directory.join(XL_STORAGE_FORMAT_FILE),
            metadata.append_to(Vec::new()).unwrap(),
        )
        .unwrap();
    }
}

#[tokio::test]
async fn latest_read_is_retryable_until_a_drive_reconnects_with_the_second_copy() {
    let drives: Vec<_> = (0..4).map(|_| DriveDirectory::create(BUCKET)).collect();
    let mut version = new_file_info(KEY, 2, 2);
    version.volume = BUCKET.into();
    version.version_id = uuid::Uuid::new_v4().to_string();
    version.data_dir = uuid::Uuid::new_v4().to_string();
    version.mod_time = Timestamp::from_secs_nanos(1_700_000_000, 0);
    drives[0].0.store(version.clone(), 0);
    drives[3].0.store(version.clone(), 3);
    let slots = Arc::new(Mutex::new(vec![
        Some(drives[0].1.clone()),
        Some(drives[1].1.clone()),
        Some(drives[2].1.clone()),
        None,
    ]));
    let set = ErasureObjects {
        set_drive_count: 4,
        default_parity_count: 2,
        set_index: 0,
        pool_index: 0,
        get_disks: Arc::new({
            let slots = slots.clone();
            move || slots.lock().unwrap().clone()
        }),
        get_lockers: Arc::new(|| (Vec::new(), String::new())),
        get_endpoints: Arc::new(Vec::new),
        get_endpoint_strings: Arc::new(Vec::new),
        ns_mutex: new_ns_lock(false),
        deps: ObjectLayerDeps::standalone(),
    };
    let options = ObjectOptions {
        versioned: true,
        ..Default::default()
    };
    let unavailable = set.get_object_info(BUCKET, KEY, options.clone()).await.unwrap_err();
    slots.lock().unwrap()[3] = Some(drives[3].1.clone());
    let available = set.get_object_info(BUCKET, KEY, options).await.unwrap();
    assert_eq!(available.version_id, version.version_id);
    assert_eq!(available.mod_time, version.mod_time);
    assert!(is_err_read_quorum(&unavailable), "{unavailable:#}");
}

// A stored version of the object whose single part is `part_size` bytes, coded `data_blocks`+`parity_blocks`.
fn stored_version(part_size: i64, data_blocks: isize, parity_blocks: isize) -> FileInfo {
    let mut version = new_file_info(KEY, data_blocks, parity_blocks);
    version.volume = BUCKET.into();
    version.version_id = uuid::Uuid::new_v4().to_string();
    version.data_dir = uuid::Uuid::new_v4().to_string();
    version.mod_time = Timestamp::from_secs_nanos(1_700_000_000, 0);
    version.size = part_size;
    version.parts = vec![ObjectPartInfo { number: 1, size: part_size, ..Default::default() }];
    version
}

// The xl.meta of `version` as the drive at `position` of the set holds it.
fn drive_holding(mut version: FileInfo, position: usize) -> Arc<dyn StorageAPI> {
    version.erasure.index = version.erasure.distribution[position];
    let mut metadata = XlMetaV2::default();
    metadata.add_version(version).expect("the version is stored");
    Arc::new(drive::MetadataDrive::new(Ok(metadata.append_to(Vec::new()).expect("xl.meta is written"))))
}

#[tokio::test]
async fn an_object_coded_without_parity_asks_every_drive_of_the_set_for_its_metadata() {
    let version = stored_version(4, 4, 0);
    let silent = Arc::new(drive::MetadataDrive::new(Err(StorageError::DiskAccessDenied))) as Arc<dyn StorageAPI>;
    let set = erasure_set((0..3).map(|position| Some(drive_holding(version.clone(), position))).chain([Some(silent)]).collect());

    let error = set.get_object_info(BUCKET, KEY, ObjectOptions { versioned: true, ..Default::default() }).await.unwrap_err();
    assert!(is_err_read_quorum(&error), "a version spread over all four drives has no parity left once one drive stops answering: {error:?}");
}

#[tokio::test]
async fn metadata_the_drives_disagree_about_is_absent_to_a_read_and_never_serves_a_copy() {
    let set = erasure_set((0..4).map(|position| Some(drive_holding(stored_version(4 * (position as i64 + 1), 2, 2), position))).collect());
    let options = ObjectOptions { versioned: true, ..Default::default() };

    let read = set.get_object_info(BUCKET, KEY, options.clone()).await.unwrap_err();
    assert!(is_err_object_not_found(&read), "every drive answered, so a version none of them agrees on is absent for the client: {read:?}");
    let listing = set.read_listing_file_info(BUCKET, KEY).await.unwrap_err();
    assert!(is_err_read_quorum(&listing), "listing recovery will not decode metadata that has no quorum: {listing:?}");
    let metadata = match set.read_quorum_file_info(ObjectRef::new(BUCKET, KEY), &options).await {
        Ok(_) => panic!("four drives describing four different versions leave no copy source"),
        Err(error) => error,
    };
    assert!(is_err_object_not_found(&metadata), "a copy source the quorum cannot agree on is absent, not half-read: {metadata:?}");
}

#[tokio::test]
async fn a_file_info_lookup_of_metadata_the_drives_disagree_about_is_absent_to_its_caller() {
    let set = erasure_set((0..4).map(|position| Some(drive_holding(stored_version(4 * (position as i64 + 1), 2, 2), position))).collect());
    let options = ObjectOptions { versioned: true, ..Default::default() };

    let error = match set.get_object_file_info(BUCKET, KEY, &options, false).await {
        Ok(found) => panic!("four drives describing four different versions agree on no file info: {:?}", found.0.version_id),
        Err(error) => error,
    };
    assert!(is_err_object_not_found(&error), "the caller of a file info lookup learns that the name is absent, not that the drives disagree: {error:?}");
}

#[tokio::test]
async fn metadata_whose_copies_disagree_about_the_erasure_distribution_is_absent_and_deletes_nothing() {
    let agreed = stored_version(4, 2, 2);
    let holding: Vec<Arc<drive::MetadataDrive>> = (0..4)
        .map(|position| {
            let mut version = agreed.clone();
            version.erasure.distribution.rotate_left(position);
            version.erasure.index = version.erasure.distribution[position];
            let mut metadata = XlMetaV2::default();
            metadata.add_version(version).expect("the version is stored");
            Arc::new(drive::MetadataDrive::new(Ok(metadata.append_to(Vec::new()).expect("xl.meta is written"))))
        })
        .collect();
    let set = erasure_set(holding.iter().map(|disk| Some(disk.clone() as Arc<dyn StorageAPI>)).collect());
    let options = ObjectOptions { versioned: true, ..Default::default() };

    let error = set.get_object_info(BUCKET, KEY, options).await.unwrap_err();

    assert!(is_err_object_not_found(&error), "four copies that disagree about where the shards of one version live answer no readable object: {error:?}");
    assert!(!is_err_read_quorum(&error), "a copy set that disagrees on the layout is not made readable by waiting for a drive: {error:?}");
    for disk in &holding {
        assert_eq!(disk.write_attempts(), 0, "a version every drive holds is never deleted as dangling");
    }
}

#[tokio::test]
async fn metadata_the_online_drives_disagree_about_stays_a_quorum_loss_while_a_drive_is_offline() {
    let set = erasure_set(
        (0..3)
            .map(|position| Some(drive_holding(stored_version(4 * (position as i64 + 1), 2, 2), position)))
            .chain([None])
            .collect(),
    );
    let options = ObjectOptions { versioned: true, ..Default::default() };

    let error = match set.get_object_file_info(BUCKET, KEY, &options, false).await {
        Ok(found) => panic!("three drives describing three different versions agree on no file info: {:?}", found.0.version_id),
        Err(error) => error,
    };
    assert!(
        is_err_read_quorum(&error),
        "the offline drive may still hold the copy that makes the quorum, so the disagreement is not answered as an absent object: {error:?}"
    );
    assert!(!is_err_object_not_found(&error), "answering 404 here would hide a live object that the reconnecting drive can still serve: {error:?}");
}

#[tokio::test]
async fn a_named_version_the_answering_drives_disagree_about_stays_a_quorum_loss_while_one_drive_keeps_failing() {
    let version = stored_version(4, 2, 2);
    let mut other_copy = version.clone();
    other_copy.size = 8;
    other_copy.parts[0].size = 8;
    let set = erasure_set(
        [drive_holding(version.clone(), 0), drive_holding(other_copy, 1)]
            .into_iter()
            .chain([
                Arc::new(drive::MetadataDrive::new(Err(StorageError::CorruptedBackend))) as Arc<dyn StorageAPI>,
                Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound))) as Arc<dyn StorageAPI>,
            ])
            .map(Some)
            .collect(),
    );
    let options = ObjectOptions { versioned: true, version_id: version.version_id.clone(), ..Default::default() };

    let error = match set.get_object_file_info(BUCKET, KEY, &options, false).await {
        Ok(found) => panic!("two copies of one version disagreeing about the part size agree on no file info: {:?}", found.0.version_id),
        Err(error) => error,
    };
    let quorum = s3lite_errkit::find::<_, s3lite_types::cmd::InsufficientReadQuorum>(&error).expect("copies that differ are a read quorum loss");
    assert_eq!(quorum.type_, s3lite_types::cmd::RQ_INCONSISTENT_META, "the drives name the same version, only its copies differ: {error:?}");
    assert!(
        !is_err_object_not_found(&error),
        "a drive that answered with a failure it may yet recover from can still hold the copy that makes the quorum, so this is not a missing version: {error:?}"
    );
}
