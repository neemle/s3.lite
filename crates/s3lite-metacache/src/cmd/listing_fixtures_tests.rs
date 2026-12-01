use super::{BytesBufferWriter, MetaCacheEntry, MetacacheReader, new_metacache_reader, new_metacache_writer};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{ErasureInfo, FileInfo, ObjectPartInfo, XlMetaV2};
use std::io::Cursor;

pub(crate) fn directory(name: &str) -> MetaCacheEntry {
    assert!(name.ends_with('/'));
    MetaCacheEntry { name: name.into(), ..Default::default() }
}

pub(crate) fn version(name: &str, id: u128, time: i64, deleted: bool) -> FileInfo {
    let mut info = FileInfo {
        volume: "archives".into(),
        name: name.into(),
        version_id: uuid::Uuid::from_u128(id).to_string(),
        mod_time: Timestamp::from_secs_nanos(time, 0),
        deleted,
        ..Default::default()
    };
    if !deleted {
        info.data_dir = uuid::Uuid::from_u128(1_000 + id).to_string();
        info.size = 10;
        info.erasure = ErasureInfo {
            algorithm: "ReedSolomon".into(), data_blocks: 2, parity_blocks: 2, block_size: 1 << 20,
            index: 1, distribution: vec![1, 2, 3, 4], ..Default::default()
        };
        info.parts = vec![ObjectPartInfo { number: 1, size: 10, actual_size: 10, e_tag: "etag".into(), ..Default::default() }];
    }
    info
}

pub(crate) fn versions(name: &str, versions: impl IntoIterator<Item = FileInfo>) -> MetaCacheEntry {
    let mut metadata = XlMetaV2::default();
    for version in versions {
        metadata.add_version(version).unwrap();
    }
    MetaCacheEntry { name: name.into(), metadata: metadata.append_to(Vec::new()).unwrap(), ..Default::default() }
}

pub(crate) fn object(name: &str) -> MetaCacheEntry {
    versions(name, [version(name, 1, 100, false)])
}

pub(crate) async fn stream(entries: Vec<MetaCacheEntry>) -> Vec<u8> {
    let sink = BytesBufferWriter::default();
    let mut writer = new_metacache_writer(Box::new(sink.clone()), 0);
    writer.write(entries).await.unwrap();
    writer.close().await.unwrap();
    let bytes = sink.0.lock().unwrap().clone();
    bytes
}

pub(crate) fn reader(data: Vec<u8>) -> MetacacheReader {
    new_metacache_reader(Box::new(Cursor::new(data)))
}
