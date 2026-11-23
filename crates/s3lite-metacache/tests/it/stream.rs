//! The persisted cache stream (S2 compressed msgp: version, then `true, name, metadata` per entry, `false` at the end):
//! writer and reader contract, truncation and corruption, the block writer, and the Go-written golden stream.
use anyhow::anyhow;
use crate::common::{
    FALSE, TRUE, VERSION2, deleted, dir, env, is_eof, live, names, raw_stream, reader, s2_of, str_,
    write_stream,
};
use s3lite_metacache::cmd::{
    BytesBufferWriter, METACACHE_STREAM_VERSION, MetaCacheEntry, MetacacheBlock, MetacacheReader,
    ReadFilter, new_metacache_block_writer, new_metacache_writer,
};
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_s2 as s2;
use s3lite_testkit::catch_panic;
use std::sync::Arc;

fn filter(incl_deleted: bool, incl_dirs: bool, incl_versions: bool, prefix: &str) -> ReadFilter<'_> {
    ReadFilter { incl_deleted, incl_dirs, incl_versions, prefix }
}

fn read_to_end(metacache_reader: &mut MetacacheReader) -> (Vec<(String, Vec<u8>)>, anyhow::Error) {
    let mut out = Vec::new();
    loop {
        match metacache_reader.next() {
            Ok(entry) => out.push((entry.name, entry.metadata)),
            Err(entry) => return (out, entry),
        }
    }
}

#[tokio::test]
async fn a_written_stream_reads_back_entry_for_entry() {
    env();
    let entries = vec![dir("a/"), live("a/b"), deleted("c"), live("d")];
    let want: Vec<(String, Vec<u8>)> = entries.iter().map(|entry| (entry.name.clone(), entry.metadata.clone())).collect();
    let bytes = write_stream(entries).await;
    let (got, end) = read_to_end(&mut reader(bytes));
    assert_eq!(got, want);
    assert!(is_eof(&end) && !format!("{end:#}").contains("unexpected"), "a complete stream ends with a plain EOF: {end:#}");
}

#[tokio::test]
async fn a_written_stream_is_s2_framed_and_starts_with_the_stream_version() {
    let bytes = write_stream(vec![live("a")]).await;
    assert_eq!(&bytes[..10], b"\xff\x06\x00\x00S2sTwO", "S2 stream identifier, not Snappy framing");
    let mut raw = Vec::new();
    std::io::Read::read_to_end(&mut s2::new_reader_sync(std::io::Cursor::new(bytes)), &mut raw).unwrap();
    assert_eq!(raw[0], METACACHE_STREAM_VERSION);
    assert_eq!(METACACHE_STREAM_VERSION, 2);
    assert_eq!(*raw.last().unwrap(), FALSE, "the end-of-stream marker is a msgp false");
}

#[tokio::test]
async fn a_hand_built_stream_is_the_documented_wire_format() {
    // the layout of the format comment: version, then (true, name, bin) per entry, then false
    let want = raw_stream(&[("a/", b""), ("b", b"XL2 meta")], true);
    let bytes = write_stream(vec![dir("a/"), MetaCacheEntry { name: "b".to_string(), metadata: b"XL2 meta".to_vec(), ..Default::default() }]).await;
    let mut raw = Vec::new();
    std::io::Read::read_to_end(&mut s2::new_reader_sync(std::io::Cursor::new(bytes)), &mut raw).unwrap();
    assert_eq!(raw, want);
    // and the reader accepts the hand-built form
    let (got, end) = read_to_end(&mut reader(s2_of(&want)));
    assert_eq!(got.len(), 2);
    assert!(!format!("{end:#}").contains("unexpected"));
}

#[tokio::test]
async fn an_empty_listing_writes_nothing_and_reads_as_eof() {
    let bytes = write_stream(vec![]).await;
    assert!(bytes.is_empty(), "no entry, no stream");
    let (got, end) = read_to_end(&mut reader(bytes));
    assert!(got.is_empty());
    assert!(is_eof(&end));
}

#[tokio::test]
async fn the_writer_refuses_nameless_and_unresolved_entries() {
    let sink = BytesBufferWriter::default();
    let mut w = new_metacache_writer(Box::new(sink.clone()), 0);
    let error = w.write(vec![MetaCacheEntry::default()]).await.unwrap_err();
    assert!(format!("{error:#}").contains("no name provided"), "{error:#}");
    let pending = MetaCacheEntry { name: "p".to_string(), listing_set: Some(Arc::new(1u8)), ..Default::default() };
    let error = w.write(vec![pending]).await.unwrap_err();
    assert!(format!("{error:#}").contains("unresolved listing entry"), "{error:#}");
    w.write(vec![]).await.expect("an empty batch is a no-op");
    w.close().await.unwrap();
}

#[tokio::test]
async fn a_close_without_any_write_is_fine_and_a_second_close_too() {
    let mut w = new_metacache_writer(Box::new(BytesBufferWriter::default()), 0);
    w.close().await.unwrap();
    w.close().await.unwrap();
}

#[tokio::test]
async fn the_channel_writer_streams_entries_and_reports_an_unresolved_one_on_close() {
    let sink = BytesBufferWriter::default();
    let mut w = new_metacache_writer(Box::new(sink.clone()), 0);
    let sender = w.stream().await.unwrap();
    sender.send(live("a")).await.unwrap();
    sender.send(MetaCacheEntry::default()).await.unwrap(); // nameless entries are skipped silently
    sender.send(live("b")).await.unwrap();
    drop(sender);
    w.close().await.unwrap();
    let (got, _) = read_to_end(&mut reader(sink.0.lock().unwrap().clone()));
    assert_eq!(got.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["a", "b"]);

    let sink = BytesBufferWriter::default();
    let mut w = new_metacache_writer(Box::new(sink), 0);
    let sender = w.stream().await.unwrap();
    sender.send(MetaCacheEntry { name: "p".to_string(), listing_set: Some(Arc::new(1u8)), ..Default::default() }).await.unwrap();
    drop(sender);
    let error = w.close().await.unwrap_err();
    assert!(format!("{error:#}").contains("unresolved listing entry"), "{error:#}");
}

#[test]
fn a_stream_cut_before_the_end_marker_is_an_unexpected_eof() {
    let (got, end) = read_to_end(&mut reader(s2_of(&raw_stream(&[("a", b"1"), ("b", b"2")], false))));
    assert_eq!(got.len(), 2, "the complete entries are still delivered");
    assert!(format!("{end:#}").contains("unexpected EOF"), "{end:#}");
}

#[test]
fn a_stream_cut_inside_an_entry_is_an_unexpected_eof() {
    let mut raw = raw_stream(&[("a", b"1")], false);
    raw.extend([TRUE, 0xa5, b'a', b'b']); // a 5 byte name with 2 bytes present
    let (got, end) = read_to_end(&mut reader(s2_of(&raw)));
    assert_eq!(got.len(), 1);
    assert!(format!("{end:#}").contains("unexpected EOF"), "{end:#}");

    let mut raw = raw_stream(&[("a", b"1")], false);
    raw.extend([TRUE]);
    raw.extend(str_("b"));
    raw.extend([0xc4, 0x09, 1, 2]); // 9 bytes of metadata announced, 2 present
    let (got, end) = read_to_end(&mut reader(s2_of(&raw)));
    assert_eq!(got.len(), 1);
    assert!(format!("{end:#}").contains("unexpected EOF"), "{end:#}");
}

#[test]
fn an_unknown_stream_version_is_refused_and_stays_refused() {
    for item in [0u8, 3, 9] {
        let mut metacache_reader = reader(s2_of(&[item, FALSE]));
        let error = metacache_reader.next().err().expect("an error");
        assert!(format!("{error:#}").contains(&format!("Unknown version: {item}")), "{error:#}");
        let again = metacache_reader.peek().err().expect("an error");
        assert!(format!("{again:#}").contains("Unknown version"), "the error is sticky");
    }
    // version 1 streams are still read
    let (got, end) = read_to_end(&mut reader(s2_of(&[1, TRUE, 0xa1, b'a', 0xc4, 0x00, FALSE])));
    assert_eq!(got.len(), 1);
    assert!(!format!("{end:#}").contains("unexpected"));
}

#[test]
fn a_wrong_element_type_is_an_error_not_a_panic() {
    // after the version the reader expects a bool
    let mut metacache_reader = reader(s2_of(&[VERSION2, 0xa1, b'x']));
    assert!(metacache_reader.next().is_err());
    // a name that is not a string
    let mut metacache_reader = reader(s2_of(&[VERSION2, TRUE, 0x05]));
    assert!(metacache_reader.next().is_err());
}

#[test]
fn a_huge_declared_length_on_a_short_stream_fails_cleanly() {
    // str32 / bin32 headers announcing 4 GiB - 1 with a few bytes behind them
    let mut name = vec![VERSION2, TRUE, 0xdb, 0xff, 0xff, 0xff, 0xff, 1, 2, 3];
    let outcome = catch_panic(|| {
        let mut rd = reader(s2_of(&name));
        rd.next()
    });
    assert!(outcome.expect("no panic").is_err());
    name = vec![VERSION2, TRUE, 0xa1, b'a', 0xc6, 0xff, 0xff, 0xff, 0xff, 9];
    let outcome = catch_panic(|| {
        let mut rd = reader(s2_of(&name));
        rd.next()
    });
    assert!(outcome.expect("no panic").is_err());
}

#[test]
fn every_prefix_and_every_byte_mutation_of_a_stream_ends_in_an_error_or_entries_never_a_panic() {
    let raw = raw_stream(&[("a/", b""), ("a/b", b"meta-1"), ("c", b"meta-2")], true);
    // prefixes of the decompressed stream
    for n in 0..raw.len() {
        let cut = raw[..n].to_vec();
        let outcome = catch_panic(|| {
            let mut rd = reader(s2_of(&cut));
            let (got, end) = read_to_end(&mut rd);
            (got.len(), end.to_string())
        });
        let (count, end) = outcome.unwrap_or_else(|part| panic!("prefix {n} panicked: {part}"));
        assert!(count <= 3);
        assert!(!end.is_empty());
    }
    // every single byte replaced by 0x00 / 0xff / 0xc1 (reserved marker)
    for i in 0..raw.len() {
        for item in [0x00u8, 0xff, 0xc1] {
            let mut test_raw = raw.clone();
            test_raw[i] = item;
            let outcome = catch_panic(|| {
                let mut rd = reader(s2_of(&test_raw));
                let (got, _) = read_to_end(&mut rd);
                got.len()
            });
            assert!(outcome.is_ok(), "mutation of byte {} to {:#x} panicked: {:?}", i, item, outcome.err());
        }
    }
}

#[test]
fn compressed_garbage_is_an_error() {
    let outcome = catch_panic(|| {
        let mut rd = reader(b"not an s2 stream at all".to_vec());
        rd.next().is_err()
    });
    assert_eq!(outcome, Ok(true));
}

#[tokio::test]
async fn peek_shows_the_next_entry_without_consuming_it() {
    let mut metacache_reader = reader(write_stream(vec![live("a"), live("b")]).await);
    assert_eq!(metacache_reader.peek().unwrap().name, "a");
    assert_eq!(metacache_reader.peek().unwrap().name, "a", "peek is repeatable");
    assert_eq!(metacache_reader.next().unwrap().name, "a");
    assert_eq!(metacache_reader.next().unwrap().name, "b");
    assert!(is_eof(&metacache_reader.peek().err().expect("an error")));
    assert!(metacache_reader.next_eof(), "at the end of the stream");
}

#[tokio::test]
async fn next_eof_is_false_while_entries_remain() {
    let mut metacache_reader = reader(write_stream(vec![live("a")]).await);
    assert!(!metacache_reader.next_eof());
    assert_eq!(metacache_reader.next().unwrap().name, "a");
    assert!(metacache_reader.next_eof());
}

#[tokio::test]
async fn forward_to_stops_at_the_first_name_at_or_after_the_target() {
    let bytes = write_stream(vec![live("a"), live("c"), live("e")]).await;
    let mut metacache_reader = reader(bytes.clone());
    metacache_reader.forward_to("b").unwrap();
    assert_eq!(metacache_reader.next().unwrap().name, "c");
    assert_eq!(metacache_reader.next().unwrap().name, "e");

    let mut metacache_reader = reader(bytes.clone());
    metacache_reader.forward_to("c").unwrap();
    assert_eq!(metacache_reader.next().unwrap().name, "c", "an exact match is returned");

    let mut metacache_reader = reader(bytes.clone());
    metacache_reader.forward_to("").unwrap();
    assert_eq!(metacache_reader.next().unwrap().name, "a", "an empty target does not move");

    let mut metacache_reader = reader(bytes);
    let error = metacache_reader.forward_to("z").unwrap_err();
    assert!(is_eof(&error), "past the last entry: EOF");
}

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
