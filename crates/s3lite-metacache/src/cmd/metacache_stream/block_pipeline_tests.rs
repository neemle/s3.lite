use super::*;
use crate::cmd::listing_fixtures_tests::{directory as dir, object as live};
use crate::cmd::metacache_set::get_metacache_block_info;
use crate::cmd::metacache_stream::{ReadFilter, new_metacache_block_writer, new_metacache_reader};
use s3lite_types::cmd::FileInfo;
use std::io::Cursor;
use std::sync::Mutex;

const LISTING_CHANNEL_CAPACITY: usize = 5_000;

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

#[test]
fn block_bounds_report_when_the_requested_prefix_starts_or_ends_outside_the_block() {
    let block = MetacacheBlock { first: "books/03".into(), last: "books/06".into(), ..Default::default() };
    assert!(!block.past_prefix("") && !block.ended_prefix(""));
    assert!(!block.past_prefix("books/") && !block.ended_prefix("books/"));
    assert!(block.past_prefix("audio/") && block.ended_prefix("audio/"));
    assert!(!block.past_prefix("cards/") && !block.ended_prefix("cards/"));
    assert!(!block.past_prefix("books/05") && block.ended_prefix("books/05"));
}

#[tokio::test]
async fn storing_blocks_keeps_the_first_failure_through_the_end_of_the_walk() {
    let (send, recv) = tokio::sync::mpsc::channel(3);
    let mut writer = new_metacache_block_writer(recv, Box::new(|block| {
        let first = block.n == 0;
        Box::pin(async move {
            if first { Err(anyhow::anyhow!("first block upload failed")) } else { Ok(()) }
        })
    }));
    assert_eq!(writer.block_entries, 3);
    for name in ["one/", "two/", "three/", "zz/"] {
        send.send(dir(name)).await.ok().unwrap();
    }
    drop(send);
    assert_eq!(writer.close().await.unwrap_err().to_string(), "first block upload failed");
    writer.close().await.unwrap();

    let (send, recv) = tokio::sync::mpsc::channel(4);
    let completed = Arc::new(Mutex::new(Vec::new()));
    let observed = completed.clone();
    let mut writer = new_metacache_block_writer(recv, Box::new(move |block| {
        observed.lock().unwrap().push((block.first.clone(), block.last.clone(), block.eos));
        Box::pin(std::future::ready(Ok(())))
    }));
    send.send(MetaCacheEntry::default()).await.ok().unwrap();
    send.send(dir("accepted/")).await.ok().unwrap();
    let unresolved = MetaCacheEntry { name: "unresolved".into(), listing_set: Some(Arc::new(())), ..Default::default() };
    send.send(unresolved).await.ok().unwrap();
    send.send(dir("will-not-be-written/")).await.ok().unwrap();
    drop(send);
    assert!(writer.close().await.unwrap_err().to_string().contains("unresolved listing entry"));
    assert_eq!(*completed.lock().unwrap(), [("accepted/".into(), "accepted/".into(), true)]);
}
