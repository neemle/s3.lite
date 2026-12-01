use super::*;
use crate::cmd::metacache_set::get_metacache_block_info;
use crate::cmd::metacache_stream::{ReadFilter, new_metacache_block_writer, new_metacache_reader};
use s3lite_types::cmd::{ErasureInfo, FileInfo, ObjectPartInfo, XlMetaV2};
use std::io::Cursor;
use std::sync::Mutex;

const LISTING_CHANNEL_CAPACITY: usize = 5_000;

fn dir(name: &str) -> MetaCacheEntry {
    assert!(name.ends_with('/'));
    MetaCacheEntry { name: name.into(), ..Default::default() }
}

fn live(name: &str) -> MetaCacheEntry {
    let mut meta = XlMetaV2::default();
    meta.add_version(FileInfo {
        volume: "bucket".into(),
        name: name.into(),
        version_id: uuid::Uuid::from_u128(1).to_string(),
        data_dir: uuid::Uuid::from_u128(1_001).to_string(),
        mod_time: s3lite_time::Timestamp::from_secs_nanos(100, 0),
        size: 10,
        erasure: ErasureInfo {
            algorithm: "ReedSolomon".into(),
            data_blocks: 2,
            parity_blocks: 2,
            block_size: 1 << 20,
            index: 1,
            distribution: vec![1, 2, 3, 4],
            ..Default::default()
        },
        parts: vec![ObjectPartInfo { number: 1, size: 10, actual_size: 10, e_tag: "etag".into(), ..Default::default() }],
        ..Default::default()
    }).unwrap();
    MetaCacheEntry { name: name.into(), metadata: meta.append_to(Vec::new()).unwrap(), ..Default::default() }
}

async fn write_listing_blocks(entries: impl IntoIterator<Item = MetaCacheEntry>) -> Vec<MetacacheBlock> {
    let (send, receive) = tokio::sync::mpsc::channel(LISTING_CHANNEL_CAPACITY);
    let blocks = Arc::new(Mutex::new(Vec::new()));
    let stored = blocks.clone();
    let mut writer = new_metacache_block_writer(receive, Box::new(move |block| {
        stored.lock().unwrap().push(block.clone());
        Box::pin(async { Ok(()) })
    }));
    for entry in entries {
        send.send(entry).await.unwrap();
    }
    drop(send);
    writer.close().await.unwrap();
    let mut blocks = blocks.lock().unwrap();
    std::mem::take(&mut *blocks)
}

#[tokio::test]
async fn a_prefix_listing_includes_the_first_object_after_the_production_block_cut() {
    let archive = (0..LISTING_CHANNEL_CAPACITY - 2).map(|index| dir(&format!("archive/{index:04}/")));
    let entries = archive.chain([live("year/2024/report.csv"), live("year/2025/report.csv"), dir("zz/")]);
    let blocks = write_listing_blocks(entries).await;
    assert_eq!(blocks.len(), 2);
    let mut second = new_metacache_reader(Box::new(Cursor::new(blocks[1].data.clone())));
    assert_eq!(second.next().unwrap().name, "year/2025/report.csv");
    let first_keys: Vec<_> = blocks.iter().map(|block| block.first.clone()).collect();
    let prefix = "year/";
    let filter = ReadFilter { incl_deleted: false, incl_dirs: false, incl_versions: false, prefix };
    let mut listed = Vec::new();

    for block in blocks {
        let file = FileInfo { metadata: block.header_kv(), ..Default::default() };
        let header = get_metacache_block_info(&file, block.n).unwrap();
        if header.past_prefix(prefix) {
            break;
        }
        let mut reader = new_metacache_reader(Box::new(Cursor::new(block.data)));
        let (entries, error) = reader.read_n(-1, filter);
        assert!(error.as_ref().is_some_and(s3lite_errkit::is_stream_end), "{error:?}");
        listed.extend(entries.entries.0.into_iter().map(|entry| entry.name));
    }

    assert_eq!(listed, ["year/2024/report.csv", "year/2025/report.csv"], "saved first keys: {first_keys:?}");
}

#[tokio::test]
async fn a_listing_without_a_cut_keeps_the_existing_header_bytes() {
    let blocks = write_listing_blocks([dir("archive/"), live("year/2025/report.csv")]).await;
    assert_eq!(blocks.len(), 1);
    let header = blocks[0].header_kv();
    assert_eq!(header.len(), 1);
    assert_eq!(
        header["x-s3lite-internal--metacache-part-0"].as_bytes(),
        br#"{"f":"archive/","l":"year/2025/report.csv","eos":true}"#,
    );
}
