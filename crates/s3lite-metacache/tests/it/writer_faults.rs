//! The cache stream writer and the block writer against outputs that refuse to take data, writers that are used after
//! their end, and entries that cannot be written.
use anyhow::anyhow;
use crate::common::{is_eof, live, names, reader};
use s3lite_metacache::cmd::{
    BytesBufferWriter, MetaCacheEntry, MetacacheBlock, MetacacheBlockWriter, ReadFilter,
    new_metacache_block_writer, new_metacache_writer,
};
use s3lite_ports::ports::storage::StorageAPI;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use tokio::io::AsyncWrite;

/// An output whose n-th write (counting from 0) fails, and whose flush can fail.
#[derive(Clone)]
struct RefusingSink {
    writes: Arc<AtomicUsize>,
    refused_write: usize,
    refuse_flush: bool,
}

impl RefusingSink {
    fn refusing_write(refused_write: usize) -> Self {
        RefusingSink { writes: Arc::default(), refused_write, refuse_flush: false }
    }
    fn refusing_flush() -> Self {
        RefusingSink { writes: Arc::default(), refused_write: usize::MAX, refuse_flush: true }
    }
}

impl AsyncWrite for RefusingSink {
    fn poll_write(self: Pin<&mut Self>, _context: &mut Context<'_>, buffer: &[u8]) -> Poll<std::io::Result<usize>> {
        if self.writes.fetch_add(1, Ordering::SeqCst) == self.refused_write {
            return Poll::Ready(Err(std::io::Error::other("sink refused the write")));
        }
        Poll::Ready(Ok(buffer.len()))
    }
    fn poll_flush(self: Pin<&mut Self>, _context: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        if self.refuse_flush {
            return Poll::Ready(Err(std::io::Error::other("sink refused the flush")));
        }
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _context: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

/// Entries whose metadata does not compress, so that the stream fills several blocks.
fn heavy_entries() -> Vec<MetaCacheEntry> {
    let mut state = 0x2545_f491_4f6c_dd1du64;
    (0..3)
        .map(|index| {
            let metadata = (0..150_000)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    state as u8
                })
                .collect();
            MetaCacheEntry { name: format!("heavy-{index}"), metadata, ..Default::default() }
        })
        .collect()
}

fn texts(errors: Vec<anyhow::Error>) -> Vec<String> {
    errors.iter().map(|error| format!("{error:#}")).collect()
}

#[tokio::test]
async fn an_output_that_refuses_a_write_fails_the_writer_before_it_is_closed_or_when_it_is() {
    for refused_write in 0..2 {
        let mut writer = new_metacache_writer(Box::new(RefusingSink::refusing_write(refused_write)), 0);
        let mut errors = Vec::new();
        errors.extend(writer.write(heavy_entries()).await.err());
        errors.extend(writer.close().await.err());
        let errors = texts(errors);
        assert!(!errors.is_empty(), "write {refused_write}: the refusal must not be swallowed");
        assert!(errors.iter().all(|error| error.contains("sink refused the write")), "write {refused_write}: {errors:?}");
    }
    let mut healthy = new_metacache_writer(Box::new(RefusingSink::refusing_write(usize::MAX)), 0);
    healthy.write(heavy_entries()).await.unwrap();
    healthy.close().await.unwrap();
}

#[tokio::test]
async fn an_output_that_refuses_the_flush_fails_the_close() {
    let mut writer = new_metacache_writer(Box::new(RefusingSink::refusing_flush()), 0);
    writer.write(vec![live("a")]).await.unwrap();
    let error = writer.close().await.unwrap_err();
    assert!(format!("{error:#}").contains("sink refused the flush"), "{error:#}");
}

#[tokio::test]
async fn an_output_that_refuses_a_write_fails_the_stream_when_it_is_closed() {
    let mut writer = new_metacache_writer(Box::new(RefusingSink::refusing_write(1)), 0);
    let sender = writer.stream().await.expect("the stream starts, the first write goes through");
    for entry in heavy_entries() {
        sender.send(entry).await.unwrap();
    }
    drop(sender);
    let error = writer.close().await.unwrap_err();
    assert!(format!("{error:#}").contains("sink refused the write"), "{error:#}");
}

#[tokio::test]
async fn an_output_that_refuses_the_first_write_keeps_the_stream_from_starting() {
    let mut writer = new_metacache_writer(Box::new(RefusingSink::refusing_write(0)), 0);
    let mut errors = Vec::new();
    match writer.stream().await {
        Ok(sender) => {
            drop(sender);
            errors.extend(writer.close().await.err());
        }
        Err(error) => errors.push(error),
    }
    assert!(!errors.is_empty(), "the refusal is reported by the start or by the close");
    assert!(texts(errors)[0].contains("sink refused the write"));
}

#[tokio::test]
async fn a_closed_writer_refuses_more_entries_until_it_is_reset_onto_a_new_output() {
    let first = BytesBufferWriter::default();
    let mut writer = new_metacache_writer(Box::new(first.clone()), 0);
    writer.write(vec![live("a")]).await.unwrap();
    writer.close().await.unwrap();
    assert!(format!("{:#}", writer.write(vec![live("b")]).await.unwrap_err()).contains("closed"));
    assert!(format!("{:#}", writer.stream().await.unwrap_err()).contains("closed"));
    writer.close().await.expect("closing a closed writer is fine");

    let second = BytesBufferWriter::default();
    writer.reset(Box::new(second.clone()));
    writer.close().await.expect("a reset writer that never wrote has nothing to close");
    writer.write(vec![live("b")]).await.unwrap();
    writer.close().await.unwrap();
    let names_in = |sink: &BytesBufferWriter| {
        let (entries, end) = reader(sink.0.lock().unwrap().clone()).read_n(10, ReadFilter { incl_deleted: true, incl_dirs: true, incl_versions: true, prefix: "" });
        assert!(end.is_some_and(|end| is_eof(&end)));
        names(&entries.entries)
    };
    assert_eq!(names_in(&first), ["a"]);
    assert_eq!(names_in(&second), ["b"]);
}

#[tokio::test]
async fn the_channel_writer_keeps_the_first_error_and_drops_what_follows() {
    let sink = BytesBufferWriter::default();
    let mut writer = new_metacache_writer(Box::new(sink), 0);
    let sender = writer.stream().await.unwrap();
    let pending = |name: &str| MetaCacheEntry { name: name.to_string(), listing_set: Some(Arc::new(1u8)), ..Default::default() };
    sender.send(pending("p")).await.unwrap();
    sender.send(pending("q")).await.unwrap(); // the second unresolved entry finds the error already set
    sender.send(live("after")).await.unwrap();
    drop(sender);
    let error = writer.close().await.unwrap_err();
    assert!(format!("{error:#}").contains("unresolved listing entry"), "{error:#}");
}

/// What the store callback of a block writer saw: (block number, first, last, end of stream).
type SeenBlocks = Arc<Mutex<Vec<(i32, String, String, bool)>>>;

fn recording_block_writer(capacity: usize, fail_block: Option<i32>) -> (tokio::sync::mpsc::Sender<MetaCacheEntry>, MetacacheBlockWriter, SeenBlocks) {
    let (sender, receiver) = tokio::sync::mpsc::channel(capacity);
    let seen: SeenBlocks = Arc::default();
    let seen_by_callback = seen.clone();
    let writer = new_metacache_block_writer(
        receiver,
        Box::new(move |block: &mut MetacacheBlock| {
            seen_by_callback.lock().unwrap().push((block.n, block.first.clone(), block.last.clone(), block.eos));
            let refused = fail_block == Some(block.n);
            Box::pin(async move { if refused { Err(anyhow::anyhow!("store refused the block")) } else { Ok(()) } })
        }),
    );
    (sender, writer, seen)
}

#[tokio::test]
async fn the_first_error_of_the_store_is_kept_although_a_later_block_is_stored() {
    let (sender, mut writer, seen) = recording_block_writer(4, Some(0));
    for entry in [live("a"), live("b"), live("c"), live("d")] {
        sender.send(entry).await.unwrap();
    }
    sender.send(MetaCacheEntry::default()).await.unwrap(); // nameless entries are skipped
    sender.send(live("e")).await.unwrap();
    drop(sender);
    let error = writer.close().await.unwrap_err();
    assert!(format!("{error:#}").contains("store refused the block"), "{error:#}");
    let numbers: Vec<i32> = seen.lock().unwrap().iter().map(|block| block.0).collect();
    assert_eq!(numbers, [0, 1], "the last block is stored although the first was refused, and its success does not hide the refusal");
}

#[tokio::test]
async fn the_block_writer_reports_an_unresolved_entry_and_does_not_count_it_as_the_end_of_the_block() {
    let (sender, mut writer, seen) = recording_block_writer(8, None);
    sender.send(live("a")).await.unwrap();
    sender.send(MetaCacheEntry { name: "p".to_string(), listing_set: Some(Arc::new(1u8)), ..Default::default() }).await.unwrap();
    drop(sender);
    let error = writer.close().await;
    assert!(format!("{:#}", error.unwrap_err()).contains("unresolved listing entry"));
    let blocks = seen.lock().unwrap();
    assert_eq!(blocks.len(), 1);
    assert_eq!((blocks[0].1.as_str(), blocks[0].2.as_str(), blocks[0].3), ("a", "a", true), "the refused entry did not become the last name");
}

#[tokio::test]
async fn a_block_writer_can_be_closed_twice() {
    let (sender, mut writer, _) = recording_block_writer(4, None);
    sender.send(live("a")).await.unwrap();
    drop(sender);
    writer.close().await.unwrap();
    writer.close().await.expect("the second close has nothing left to wait for");
}

#[tokio::test]
async fn a_refused_write_is_reported_exactly_when_it_happens_wherever_the_block_boundary_falls() {
    // blocks of 8 KiB: sliding the size of the first entry moves the block boundary through every part of the entries
    // that follow it (the more marker, the name, the metadata) and through the end marker
    for first_size in 8_150..8_230usize {
        for refused_write in 0..4 {
            let sink = RefusingSink::refusing_write(refused_write);
            let writes = sink.writes.clone();
            let mut writer = new_metacache_writer(Box::new(sink), 8 << 10);
            let first = MetaCacheEntry { name: "a".to_string(), metadata: (0..first_size).map(|index| (index % 251) as u8).collect(), ..Default::default() };
            let mut errors = Vec::new();
            errors.extend(writer.write(vec![first, MetaCacheEntry { name: "b".to_string(), metadata: vec![7], ..Default::default() }]).await.err());
            errors.extend(writer.close().await.err());
            let reached = writes.load(Ordering::SeqCst) > refused_write;
            assert_eq!(!errors.is_empty(), reached, "first entry of {first_size} bytes, write {refused_write} refused: {errors:?}");
        }
    }
}
