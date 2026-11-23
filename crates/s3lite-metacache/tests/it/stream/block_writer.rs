use crate::common::*;
use s3lite_metacache::cmd::*;
use s3lite_s2 as s2;
use s3lite_testkit::catch_panic;
use std::sync::Arc;
use crate::stream::stream_an::{filter, read_to_end};

#[tokio::test]
async fn forward_to_after_a_peek_drops_the_peeked_entry_when_it_sorts_before() {
    let mut metacache_reader = reader(write_stream(vec![live("a"), live("c")]).await);
    assert_eq!(metacache_reader.peek().unwrap().name, "a");
    metacache_reader.forward_to("b").unwrap();
    assert_eq!(metacache_reader.next().unwrap().name, "c");
    let mut metacache_reader = reader(write_stream(vec![live("a"), live("c")]).await);
    metacache_reader.peek().unwrap();
    metacache_reader.forward_to("a").unwrap();
    assert_eq!(metacache_reader.next().unwrap().name, "a", "the peeked entry already qualifies");
}

#[tokio::test]
async fn read_n_returns_the_requested_count_with_the_requested_kinds() {
    let entries = || vec![dir("a/"), live("b"), deleted("c"), live("d"), live("e")];
    let bytes = write_stream(entries()).await;

    let (res, error) = reader(bytes.clone()).read_n(2, filter(true, true, false, ""));
    assert!(error.is_none());
    assert_eq!(names(&res.entries), ["a/", "b"], "directories included");

    let (res, error) = reader(bytes.clone()).read_n(10, filter(false, false, false, ""));
    assert!(is_eof(&error.unwrap()), "fewer than requested: EOF accompanies the entries");
    assert_eq!(names(&res.entries), ["b", "d", "e"], "no directories, no delete markers");

    let (res, _) = reader(bytes.clone()).read_n(10, filter(true, false, false, ""));
    assert_eq!(names(&res.entries), ["b", "c", "d", "e"], "delete markers included");

    let (res, error) = reader(bytes.clone()).read_n(-1, filter(true, true, true, ""));
    assert!(error.is_some());
    assert_eq!(res.len(), 5, "n < 0 reads everything");

    let (res, error) = reader(bytes).read_n(0, filter(true, true, true, ""));
    assert!(error.is_none() && res.len() == 0, "zero entries requested");
}

#[tokio::test]
async fn read_n_with_a_prefix_stops_at_the_end_of_the_prefix_range() {
    let bytes = write_stream(vec![live("a1"), live("b1"), live("b2"), live("c1")]).await;
    let (res, error) = reader(bytes.clone()).read_n(10, filter(true, true, true, "b"));
    assert_eq!(names(&res.entries), ["b1", "b2"]);
    assert!(is_eof(&error.unwrap()), "the prefix range is exhausted");
    let (res, error) = reader(bytes).read_n(10, filter(true, true, true, "zz"));
    assert!(res.len() == 0 && error.is_some());
}

#[tokio::test]
async fn read_fn_visits_entries_until_the_callback_says_stop() {
    let mut metacache_reader = reader(write_stream(vec![live("a"), live("b"), live("c")]).await);
    let mut seen = Vec::new();
    metacache_reader.read_fn(&mut |entry| {
        seen.push(entry.name.clone());
        entry.name != "b"
    })
    .ok();
    assert_eq!(seen, ["a", "b"]);
    assert_eq!(metacache_reader.next().unwrap().name, "c", "the entry after the stop is still readable");
}

#[tokio::test]
async fn close_releases_the_reader_and_is_idempotent() {
    let mut metacache_reader = reader(write_stream(vec![live("a")]).await);
    metacache_reader.next().unwrap();
    metacache_reader.close().unwrap();
    metacache_reader.close().unwrap();
}

#[tokio::test]
async fn the_block_writer_cuts_blocks_by_channel_capacity_and_names_their_range() {
    env();
    // channel capacity 4 -> blocks of 3 entries (capacity - 1)
    let (sender, receiver) = tokio::sync::mpsc::channel(4);
    let blocks: Arc<std::sync::Mutex<Vec<(i32, String, String, bool, Vec<u8>)>>> = Default::default();
    let b2 = blocks.clone();
    let mut bw = new_metacache_block_writer(
        receiver,
        Box::new(move |second: &mut MetacacheBlock| {
            let b2 = b2.clone();
            let item = (second.n, second.first.clone(), second.last.clone(), second.eos, second.data.clone());
            Box::pin(async move {
                b2.lock().unwrap().push(item);
                Ok(())
            })
        }),
    );
    for n in ["a", "b", "c", "d", "e", "f", "g"] {
        sender.send(live(n)).await.unwrap();
    }
    drop(sender);
    bw.close().await.unwrap();
    let got = blocks.lock().unwrap().clone();
    let ranges: Vec<(i32, &str, &str, bool)> = got.iter().map(|second| (second.0, second.1.as_str(), second.2.as_str(), second.3)).collect();
    // pinned (same in the Go source): the entry that triggers a cut is written into the NEW block but the first-name
    // register was cleared by the cut, so every later block names its SECOND entry as `First` (block 1 holds d,e,f but
    // says First = "e") and the final block has an empty `First`. Marker lookups still land on the right block because
    // `First` only ever errs upward, but `pastPrefix` can wrongly report a block as past a prefix its first entry has.
    assert_eq!(ranges, [(0, "a", "c", false), (1, "e", "f", false), (2, "", "g", true)]);
    // each block is a complete stream of its own entries
    for (i, want) in [["a", "b", "c"].as_slice(), ["d", "e", "f"].as_slice(), ["g"].as_slice()].into_iter().enumerate() {
        let (block, end) = read_to_end(&mut reader(got[i].4.clone()));
        assert_eq!(block.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), want, "block {i}");
        assert!(!format!("{end:#}").contains("unexpected"));
    }
    let b1 = MetacacheBlock { first: got[1].1.clone(), last: got[1].2.clone(), ..Default::default() };
    assert!(b1.past_prefix("d"), "the block that holds d is reported as past the prefix d (the First quirk)");
}

#[tokio::test]
async fn the_block_writer_with_no_entries_writes_one_empty_end_of_stream_block() {
    env();
    let (sender, receiver) = tokio::sync::mpsc::channel(4);
    let blocks: Arc<std::sync::Mutex<Vec<(i32, bool, usize)>>> = Default::default();
    let b2 = blocks.clone();
    let mut bw = new_metacache_block_writer(
        receiver,
        Box::new(move |metacache_block: &mut MetacacheBlock| {
            let b2 = b2.clone();
            let item = (metacache_block.n, metacache_block.eos, metacache_block.data.len());
            Box::pin(async move {
                b2.lock().unwrap().push(item);
                Ok(())
            })
        }),
    );
    drop(sender);
    bw.close().await.unwrap();
    let got = blocks.lock().unwrap().clone();
    assert_eq!(got.len(), 1);
    assert_eq!((got[0].0, got[0].1), (0, true));
}

#[tokio::test]
async fn a_panicking_store_callback_is_swallowed_by_the_block_writer_pinned() {
    // pinned bug: the writer task panics inside the callback, `Close` ignores the join error and answers Ok, so the caller
    // is told the listing was saved when nothing was.
    env();
    let (sender, receiver) = tokio::sync::mpsc::channel(4);
    let mut bw = new_metacache_block_writer(receiver, Box::new(|_b: &mut MetacacheBlock| -> futures::future::BoxFuture<'_, anyhow::Result<()>> { panic!("store callback panicked") }));
    sender.send(live("a")).await.unwrap();
    drop(sender);
    assert!(bw.close().await.is_ok(), "the panic of the callback is lost");
}

#[tokio::test]
async fn the_block_writer_reports_the_error_of_the_store_callback() {
    env();
    let (sender, receiver) = tokio::sync::mpsc::channel(4);
    let mut bw = new_metacache_block_writer(receiver, Box::new(|_b: &mut MetacacheBlock| Box::pin(async { Err(anyhow::anyhow!("disk full")) })));
    sender.send(live("a")).await.unwrap();
    drop(sender);
    let error = bw.close().await.unwrap_err();
    assert!(format!("{error:#}").contains("disk full"), "{error:#}");
}

#[test]
fn the_go_written_golden_stream_reads_and_the_rust_rewrite_reads_back_identically() {
    let test_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/go_golden/cmd/testdata/metacache.s2");
    let go = std::fs::read(&test_path).unwrap_or_else(|error| panic!("read {}: {}", test_path.display(), error));
    assert_eq!(&go[..10], b"\xff\x06\x00\x00S2sTwO", "Go writes the S2 stream identifier");
    let (entries, end) = read_to_end(&mut reader(go));
    assert!(entries.len() > 10, "only {} entries decoded", entries.len());
    assert!(!format!("{end:#}").contains("unexpected"), "the Go stream is complete: {end:#}");
    assert!(entries.windows(2).all(|w| w[0].0 <= w[1].0), "the stream is sorted");

    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let out = rt.block_on(write_stream(entries.iter().map(|(n, block_on)| MetaCacheEntry { name: n.clone(), metadata: block_on.clone(), ..Default::default() }).collect()));
    let (again, end) = read_to_end(&mut reader(out));
    assert_eq!(again, entries, "the Rust rewrite reads back entry for entry");
    assert!(!format!("{end:#}").contains("unexpected"));
}

#[tokio::test]
async fn a_writer_with_reusable_blocks_writes_the_same_stream() {
    let entries = || vec![live("a"), live("b")];
    let plain = write_stream(entries()).await;
    let sink = BytesBufferWriter::default();
    let mut writer = new_metacache_writer(Box::new(sink.clone()), 0);
    writer.reuse_blocks = true;
    writer.write(entries()).await.unwrap();
    writer.close().await.unwrap();
    assert_eq!(sink.0.lock().unwrap().clone(), plain, "giving the metadata buffers back changes nothing in the stream");

    let mut flagged = entries();
    flagged[0].reusable = true;
    assert_eq!(write_stream(flagged).await, plain);
}

#[tokio::test]
async fn the_in_memory_output_can_be_shut_down() {
    use tokio::io::AsyncWriteExt;
    let mut sink = BytesBufferWriter::default();
    sink.write_all(b"data").await.unwrap();
    sink.shutdown().await.unwrap();
    assert_eq!(sink.0.lock().unwrap().as_slice(), b"data");
}

#[tokio::test]
async fn next_eof_is_false_while_an_entry_is_peeked() {
    let mut metacache_reader = reader(write_stream(vec![live("a")]).await);
    metacache_reader.peek().unwrap();
    assert!(!metacache_reader.next_eof(), "the peeked entry is still to be read");
}
