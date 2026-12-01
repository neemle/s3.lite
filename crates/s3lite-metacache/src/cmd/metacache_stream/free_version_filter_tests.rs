use crate::cmd::{BytesBufferWriter, ListPathOptions, MetaCacheEntry, new_metacache_reader, new_metacache_writer};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{ErasureInfo, FileInfo, ObjectPartInfo, XlMetaV2};
use std::io::Cursor;

pub(crate) fn expired_remote_object(name: &str) -> MetaCacheEntry {
    let version = uuid::Uuid::from_u128(1).to_string();
    let mut metadata = XlMetaV2::default();
    metadata.add_version(FileInfo {
        volume: "reports".into(), name: name.into(), version_id: version.clone(),
        data_dir: uuid::Uuid::from_u128(2).to_string(), size: 10,
        mod_time: Timestamp::from_secs_nanos(1_700_000_000, 0),
        transition_status: "complete".into(), transitioned_obj_name: "monthly-report".into(),
        transition_version_id: "remote-version".into(), transition_tier: "COLD".into(),
        erasure: ErasureInfo {
            algorithm: "ReedSolomon".into(), data_blocks: 2, parity_blocks: 2,
            block_size: 1 << 20, index: 1, distribution: vec![1, 2, 3, 4], ..Default::default()
        },
        parts: vec![ObjectPartInfo { number: 1, size: 10, actual_size: 10, e_tag: "etag".into(), ..Default::default() }],
        ..Default::default()
    }).unwrap();
    let mut removed = FileInfo { version_id: version, ..Default::default() };
    removed.set_tier_free_version_id(&uuid::Uuid::from_u128(3).to_string());
    metadata.delete_version(removed).unwrap();
    assert_eq!(metadata.versions.len(), 1);
    assert!(metadata.versions[0].header.free_version());
    MetaCacheEntry { name: name.into(), metadata: metadata.append_to(Vec::new()).unwrap(), ..Default::default() }
}

async fn cached_versions(recursive: bool, missing_name: &str, visible_name: &str) {
    let prior = expired_remote_object(missing_name);
    let visible = MetaCacheEntry { name: visible_name.into(), ..Default::default() };
    let mut entries = vec![prior, visible];
    entries.sort_by(|left, right| left.name.cmp(&right.name));
    let sink = BytesBufferWriter::default();
    let mut writer = new_metacache_writer(Box::new(sink.clone()), 0);
    writer.write(entries).await.unwrap();
    writer.close().await.unwrap();
    let data = sink.0.lock().unwrap().clone();

    let mut reader = new_metacache_reader(Box::new(Cursor::new(data)));
    let options = ListPathOptions {
        prefix: "reports/".into(), separator: "/".into(), include_directories: true,
        recursive, versioned: true, incl_deleted: true, limit: 10, ..Default::default()
    };
    let (page, status) = reader.filter(options);
    assert_eq!(page.entries.names(), [visible_name]);
    assert!(status.as_ref().is_some_and(s3lite_errkit::is_stream_end));
}

#[tokio::test]
async fn cached_nonrecursive_versions_omit_expired_remote_objects() {
    cached_versions(false, "reports/archived", "reports/current/").await;
}

#[tokio::test]
async fn cached_recursive_versions_omit_expired_remote_objects_at_every_position() {
    cached_versions(true, "reports/archived", "reports/current/").await;
    cached_versions(true, "reports/retired", "reports/current/").await;
}
