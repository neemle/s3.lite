use crate::common::*;
use s3lite_metacache::cmd::*;
use s3lite_s2 as s2;
use s3lite_testkit::catch_panic;
use std::sync::Arc;

pub(super) fn filter(incl_deleted: bool, incl_dirs: bool, incl_versions: bool, prefix: &str) -> ReadFilter<'_> {
    ReadFilter { incl_deleted, incl_dirs, incl_versions, prefix }
}

pub(super) fn read_to_end(metacache_reader: &mut MetacacheReader) -> (Vec<(String, Vec<u8>)>, anyhow::Error) {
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
