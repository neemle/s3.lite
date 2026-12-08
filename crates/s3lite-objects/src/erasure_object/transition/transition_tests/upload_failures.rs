use super::*;
use crate::internal::hash;
use crate::restore_generation_tests::drive::MetadataDrive;
use s3lite_types::reloc::readers::PutObjReader;
use std::io::Cursor;

// An object big enough that its shards are too large to travel inside xl.meta.
const SHARD_SIZED_BODY: usize = 64 * 1024;
const STORED_ETAG: &str = "5d41402abc4b2a76b9719d911017c592";

fn report_body(size: usize) -> PutObjReader {
    let data: Vec<u8> = (0..size).map(|index| (index % 251) as u8).collect();
    let etag = s3lite_types::domain::types::get_md5_hash(&data);
    let reader = hash::new_reader(
        &Ctx::background(),
        Box::new(hash::PlainReader(Box::new(Cursor::new(data)))),
        hash::Options { md5_hex: etag, size: size as i64, actual_size: size as i64, ..Default::default() },
    )
    .unwrap();
    new_put_obj_reader(Arc::new(reader))
}

fn empty_drives(count: usize) -> Vec<Arc<MetadataDrive>> {
    (0..count).map(|_| Arc::new(MetadataDrive::new(Err(StorageError::FileNotFound)))).collect()
}

fn disks_of(drives: &[Arc<MetadataDrive>]) -> Vec<Option<Arc<dyn StorageAPI>>> {
    drives.iter().map(|drive| Some(drive.clone() as Arc<dyn StorageAPI>)).collect()
}

fn transition_of<'a>(set: &'a ErasureObjects, options: &'a ObjectOptions, tier: Arc<MemoryTier>) -> Transition<'a> {
    Transition { erasure_objects: set, bucket: "reports", object: "report.csv", options, tier_driver: tier }
}

fn transition_options(written: &ObjectInfo) -> ObjectOptions {
    let mut options = ObjectOptions { versioned: true, version_id: written.version_id.clone(), m_time: written.mod_time, ..Default::default() };
    options.transition.e_tag = written.e_tag.clone();
    options.transition.tier = "archive".into();
    options
}

#[tokio::test]
async fn a_transition_of_an_object_the_drives_do_not_hold_reports_the_lookup_failure() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let options = ObjectOptions { versioned: true, ..Default::default() };
    let transition = transition_of(&set, &options, Arc::new(MemoryTier::default()));

    let error = transition.load_current().await.err().unwrap();
    assert!(is_err_object_not_found(&error), "{error:#}");
}

#[tokio::test]
async fn a_queued_transition_whose_e_tag_changed_on_disk_is_refused() {
    let mut info = object_info();
    info.metadata.insert("etag".into(), STORED_ETAG.into());
    let set = erasure_set_with_version(&info);
    let mut options = ObjectOptions { versioned: true, version_id: info.version_id.clone(), m_time: info.mod_time, ..Default::default() };
    options.transition.e_tag = "b1946ac92492d2347c6235b4d2611184".into();
    options.transition.tier = "archive".into();
    let tier = Arc::new(MemoryTier::default());
    let transition = transition_of(&set, &options, tier.clone());

    let error = transition.run().await.unwrap_err();
    assert!(is_err_object_not_found(&error), "{error:#}");
    assert!(tier.objects.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_transition_reports_the_read_error_when_the_object_is_deleted_while_it_uploads() {
    let drives = empty_drives(4);
    let set = erasure_set(disks_of(&drives));
    let versioned = ObjectOptions { versioned: true, ..Default::default() };
    let written = set.put_object("reports", "report.csv", &mut report_body(SHARD_SIZED_BODY), versioned).await.unwrap();
    let options = transition_options(&written);
    let tier = Arc::new(MemoryTier { partial_upload: true, ..Default::default() });
    let transition = transition_of(&set, &options, tier.clone());
    let (info, metadata, disks) = transition.load_current().await.unwrap().unwrap();

    let ctx = Ctx::background();
    for drive in &drives {
        drive.delete(&ctx, "reports".into(), "report.csv".into(), DeleteOptions { recursive: true, immediate: true, ..Default::default() }).await.unwrap();
    }
    let error = transition.upload(&info, metadata, disks, "archive-key").await.unwrap_err();
    assert!(s3lite_errkit::find::<_, InsufficientReadQuorum>(&error).is_some(), "{error:#}");
    let archived = tier.objects.lock().unwrap();
    let [broken] = archived.as_slice() else { panic!("the tier saw the broken stream") };
    assert!(broken.bytes.len() < SHARD_SIZED_BODY, "the tier received the whole object");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_transition_reports_the_failure_of_a_shard_reader_that_crashes() {
    let drives = empty_drives(4);
    let set = erasure_set(disks_of(&drives));
    let versioned = ObjectOptions { versioned: true, ..Default::default() };
    let written = set.put_object("reports", "report.csv", &mut report_body(SHARD_SIZED_BODY), versioned).await.unwrap();
    let options = transition_options(&written);
    let tier = Arc::new(MemoryTier { partial_upload: true, ..Default::default() });
    let transition = transition_of(&set, &options, tier.clone());
    let (info, metadata, disks) = transition.load_current().await.unwrap().unwrap();

    for drive in &drives {
        drive.crash_stream_reads();
    }
    let error = transition.upload(&info, metadata, disks, "archive-key").await.unwrap_err();
    assert!(error.to_string().contains("panicked"), "{error:#}");
    let archived = tier.objects.lock().unwrap();
    let [broken] = archived.as_slice() else { panic!("the tier saw the broken stream") };
    assert!(broken.bytes.len() < SHARD_SIZED_BODY, "the tier received the whole object");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_legacy_version_that_cannot_be_healed_stops_the_transition_before_the_upload() {
    use crate::erasure_object::local_drive_tests::DriveDirectory;
    use s3lite_types::domain::types::get_sha256_hash;

    let object = ObjectRef::new("reports", "report.csv");
    let content = b"quantity,price\n3,28\n";
    let size = content.len();
    let at = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let erasure = new_file_info(object.object, 2, 2).erasure;
    let ctx = Ctx::background();
    let coder = new_erasure(&ctx, 2, 2, erasure.block_size).unwrap();
    let shards = coder.encode_data(&ctx, content).unwrap();
    let distribution = erasure.distribution.iter().map(usize::to_string).collect::<Vec<_>>().join(",");
    let etag = s3lite_types::domain::types::get_md5_hash(content);
    let mut directories = Vec::new();
    let mut disks = Vec::new();
    for (position, index) in erasure.distribution.iter().enumerate() {
        let (directory, disk) = DriveDirectory::create_with_distribution(object.bucket, "CRCMOD");
        std::fs::create_dir_all(directory.0.join(SysDirs::standard().tmp())).unwrap();
        let path = directory.0.join(object.bucket).join(object.object);
        std::fs::create_dir(&path).unwrap();
        let shard = &shards[index - 1];
        if position == 0 {
            std::fs::write(path.join("part.1"), shard).unwrap();
        }
        let checksum = get_sha256_hash(shard);
        let legacy = format!(
            r#"{{
                "version":"1.0.1","format":"xl","stat":{{"size":{size},"modTime":"2023-11-14T22:13:20Z"}},
                "erasure":{{"algorithm":"klauspost/reedsolomon/vandermonde","data":2,"parity":2,
                           "blockSize":{},"index":{},"distribution":[{}],
                           "checksum":[{{"name":"part.1","algorithm":"sha256","hash":"{}"}}]}},
                "s3lite":{{"release":"RELEASE.2021-12-10T23-03-39Z"}},
                "meta":{{"content-type":"text/csv","etag":"{}"}},
                "parts":[{{"number":1,"size":{},"actualSize":{}}}]
            }}"#,
            erasure.block_size, index, distribution, checksum, etag, size, size
        );
        std::fs::write(path.join(XL_STORAGE_FORMAT_FILE_V1), legacy).unwrap();
        directories.push(directory);
        disks.push(Some(disk));
    }
    let endpoints: Vec<_> = disks.iter().flatten().map(|disk| disk.endpoint()).collect();
    let mut set = erasure_set(disks);
    set.get_endpoints = Arc::new(move || endpoints.clone());
    let mut options = ObjectOptions { m_time: at, ..Default::default() };
    options.transition.e_tag = etag;
    options.transition.tier = "archive".into();
    let tier = Arc::new(MemoryTier::default());
    let transition = Transition { erasure_objects: &set, bucket: object.bucket, object: object.object, options: &options, tier_driver: tier.clone() };

    let error = transition.load_current().await.err().unwrap();
    assert!(is_err_version_not_found(&error), "the heal of the unreadable legacy version must stop the transition: {error:#}");
    assert!(tier.objects.lock().unwrap().is_empty());
}