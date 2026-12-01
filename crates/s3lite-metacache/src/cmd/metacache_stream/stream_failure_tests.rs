use super::*;
use crate::cmd::{MetaCacheEntry, MetaCacheEntriesSorted};
use crate::cmd::listing_fixtures_tests::{directory, object, reader, stream, version, versions};
use s3lite_msgp as msgp;
use s3lite_types::cmd::ObjectPartInfo;
use std::io::{self, Read};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use tokio::io::{AsyncWrite, AsyncWriteExt};

fn filter(prefix: &str) -> ReadFilter<'_> {
    ReadFilter { incl_deleted: false, incl_dirs: true, incl_versions: false, prefix }
}

async fn compress(raw: Vec<u8>) -> Vec<u8> {
    let output = MemSink::default();
    let mut encoder = metacache_stream_functions::new_s2_stream_writer(output.clone(), 8 << 10);
    encoder.write_from(&raw).await.unwrap();
    encoder.close().await.unwrap();
    let compressed = output.0.lock().unwrap().clone();
    compressed
}

fn raw_entry(raw: Vec<u8>, name: &str, metadata: &[u8]) -> Vec<u8> {
    let raw = msgp::append_bool(raw, true);
    let raw = msgp::append_string(raw, name);
    msgp::append_bytes(raw, metadata)
}

fn read_all(cache: &mut MetacacheReader) -> (MetaCacheEntriesSorted, Option<anyhow::Error>) {
    cache.read_n(-1, filter(""))
}

#[tokio::test]
async fn stream_navigation_consumes_buffered_entries_once_and_reports_clean_end() {
    let bytes = stream(vec![directory("alpha/"), object("beta/item"), object("beta/leaf"), object("delta")]).await;
    let mut cache = reader(bytes.clone());
    cache.forward_to("").unwrap();
    assert!(!cache.next_eof());
    assert_eq!(cache.peek().unwrap().name, "alpha/");
    assert!(!cache.next_eof());
    cache.skip(0).unwrap();
    assert_eq!(cache.peek().unwrap().name, "alpha/");
    cache.forward_to("alpha").unwrap();
    assert_eq!(cache.next().unwrap().name, "alpha/");
    assert_eq!(cache.peek().unwrap().name, "beta/item");
    cache.forward_to("beta/leaf").unwrap();
    assert_eq!(cache.peek().unwrap().name, "beta/leaf");
    cache.skip(1).unwrap();
    assert_eq!(cache.next().unwrap().name, "delta");
    assert!(cache.next_eof());
    assert!(s3lite_errkit::is_stream_end(&cache.skip(1).unwrap_err()));
    assert!(s3lite_errkit::is_stream_end(&cache.forward_to("later").unwrap_err()));
    assert!(cache.read_n(0, filter("")).1.is_none());
    assert!(read_all(&mut cache).1.as_ref().is_some_and(s3lite_errkit::is_stream_end));
    assert!(s3lite_errkit::is_stream_end(&cache.read_fn(&mut |_| true).unwrap_err()));
    cache.close().unwrap();
    cache.close().unwrap();

    let mut cache = reader(bytes.clone());
    assert!(cache.next().unwrap().metadata.is_empty());
    let mut cache = reader(bytes.clone());
    cache.skip(2).unwrap();
    let mut visited = Vec::new();
    cache.read_fn(&mut |entry| {
        visited.push(entry.name);
        false
    }).unwrap();
    assert_eq!(visited, ["beta/leaf"]);
    assert_eq!(cache.next().unwrap().name, "delta");

    let mut cache = reader(bytes);
    let (entries, end) = cache.read_n(-1, filter("charlie/"));
    assert!(entries.entries.0.is_empty());
    assert!(end.as_ref().is_some_and(s3lite_errkit::is_stream_end));
    assert_eq!(cache.next().unwrap().name, "delta");
}

#[tokio::test]
async fn a_complete_entry_is_retained_when_the_next_saved_entry_is_truncated() {
    let version = msgp::append_uint8(Vec::new(), METACACHE_STREAM_VERSION);
    let raw = raw_entry(version, "alpha/", &[]);
    let mut truncated = raw_entry(raw, "bravo", &object("bravo").metadata);
    truncated.pop();
    let bytes = compress(truncated).await;
    let mut cache = reader(bytes.clone());
    let (entries, error) = read_all(&mut cache);
    assert_eq!(entries.entries.names(), ["alpha/"]);
    assert!(error.as_ref().is_some_and(s3lite_errkit::is_unexpected_eof));
    assert!(s3lite_errkit::is_unexpected_eof(&cache.next().err().unwrap()));
    assert!(!cache.next_eof());

    let mut cache = reader(bytes);
    cache.skip(1).unwrap();
    assert!(s3lite_errkit::is_unexpected_eof(&cache.peek().err().unwrap()));
}

#[tokio::test]
async fn damaged_stream_headers_report_the_location_and_kind_of_the_read_failure() {
    let header = msgp::append_uint8(Vec::new(), METACACHE_STREAM_VERSION);
    let with_entry = msgp::append_bool(header.clone(), true);
    let missing_name = compress(with_entry.clone()).await;
    assert!(s3lite_errkit::is_unexpected_eof(&reader(missing_name.clone()).peek().err().unwrap()));
    assert!(s3lite_errkit::is_unexpected_eof(&reader(missing_name.clone()).skip(1).unwrap_err()));
    assert!(s3lite_errkit::is_unexpected_eof(&reader(missing_name).forward_to("middle").unwrap_err()));

    let mut short_name = msgp::append_string(with_entry.clone(), "bravo");
    short_name.pop();
    let short_name = compress(short_name).await;
    assert!(s3lite_errkit::is_unexpected_eof(&reader(short_name.clone()).forward_to("middle").unwrap_err()));
    assert!(s3lite_errkit::is_unexpected_eof(&reader(short_name).next().err().unwrap()));
    let name_only = msgp::append_string(with_entry, "bravo");
    assert!(s3lite_errkit::is_unexpected_eof(&reader(compress(name_only.clone()).await).forward_to("alpha").unwrap_err()));
    assert!(s3lite_errkit::is_unexpected_eof(&reader(compress(name_only.clone()).await).skip(1).unwrap_err()));
    assert!(s3lite_errkit::is_unexpected_eof(&reader(compress(name_only.clone()).await).next().err().unwrap()));
    assert!(s3lite_errkit::is_unexpected_eof(&reader(compress(name_only.clone()).await).forward_to("middle").unwrap_err()));

    // A malformed block can place a nested container where the metadata byte string belongs.
    let invalid_blob = [name_only, vec![0x91, 0x91, 0x91, 0x91, 0x91, 0xc0]].concat();
    let bytes = compress(invalid_blob).await;
    assert!(reader(bytes.clone()).skip(1).is_err());
    assert!(reader(bytes).peek().err().unwrap().to_string().contains("type mismatch"));

    let bytes = compress(msgp::append_string(header, "entry flag must be a boolean")).await;
    assert!(reader(bytes.clone()).skip(1).unwrap_err().to_string().contains("type mismatch"));
    assert!(reader(bytes).peek().err().unwrap().to_string().contains("type mismatch"));

    let bytes = compress(msgp::append_uint8(Vec::new(), 3)).await;
    assert!(reader(bytes).peek().err().unwrap().to_string().contains("Unknown version: 3"));
    let empty_frame = compress(msgp::append_uint8(Vec::new(), METACACHE_STREAM_VERSION)).await;
    assert!(s3lite_errkit::is_unexpected_eof(&reader(empty_frame).next().err().unwrap()));
    let bytes = compress(msgp::append_string(Vec::new(), "stream version")).await;
    assert!(reader(bytes).peek().is_err());

    struct ReadInterrupted;
    impl Read for ReadInterrupted {
        fn read(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::new(io::ErrorKind::ConnectionReset, "cache read interrupted"))
        }
    }
    let mut interrupted = new_metacache_reader(Box::new(ReadInterrupted));
    assert!(interrupted.peek().err().unwrap().to_string().contains("cache read interrupted"));

    let raw = raw_entry(msgp::append_uint8(Vec::new(), METACACHE_STREAM_VERSION), "alpha/", &[]);
    let mixed = compress(msgp::append_bool(raw, true)).await;
    let mut listed = Vec::new();
    let error = reader(mixed).read_fn(&mut |entry| {
        listed.push(entry.name);
        true
    }).unwrap_err();
    assert_eq!(listed, ["alpha/"]);
    assert!(s3lite_errkit::is_unexpected_eof(&error));

    let empty = compress(msgp::append_bool(msgp::append_uint8(Vec::new(), METACACHE_STREAM_VERSION), false)).await;
    for prefix in ["", "alpha"] {
        let (entries, error) = reader(empty.clone()).read_n(-1, filter(prefix));
        assert!(entries.entries.0.is_empty());
        assert!(error.as_ref().is_some_and(s3lite_errkit::is_stream_end));
    }
}

#[derive(Default)]
struct OutputFailure { fails_when_flushing: bool }

impl AsyncWrite for OutputFailure {
    fn poll_write(self: Pin<&mut Self>, _context: &mut Context<'_>, parts: &[u8]) -> Poll<io::Result<usize>> {
        Poll::Ready(if self.fails_when_flushing { Ok(parts.len()) } else { Err(io::Error::other("cache output write failed")) })
    }

    fn poll_flush(self: Pin<&mut Self>, _context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(if self.fails_when_flushing { Err(io::Error::other("cache output flush failed")) } else { Ok(()) })
    }

    fn poll_shutdown(self: Pin<&mut Self>, _context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

#[tokio::test]
async fn the_writer_never_serializes_placeholders_and_reset_starts_a_new_saved_stream() {
    let first = BytesBufferWriter::default();
    let mut writer = new_metacache_writer(Box::new(first.clone()), 0);
    writer.write(Vec::new()).await.unwrap();
    writer.close().await.unwrap();
    assert!(first.0.lock().unwrap().is_empty());
    let unresolved = MetaCacheEntry { name: "pending".into(), listing_set: Some(Arc::new(())), ..Default::default() };
    assert!(writer.write(vec![unresolved.clone()]).await.unwrap_err().to_string().contains("unresolved listing entry"));
    assert!(writer.write(vec![MetaCacheEntry::default()]).await.unwrap_err().to_string().contains("no name provided"));
    let send = writer.stream().await.unwrap();
    send.send(MetaCacheEntry::default()).await.ok().unwrap();
    send.send(unresolved.clone()).await.ok().unwrap();
    send.send(unresolved).await.ok().unwrap();
    send.send(object("discarded")).await.ok().unwrap();
    drop(send);
    assert!(writer.close().await.unwrap_err().to_string().contains("unresolved listing entry"));
    assert!(writer.write(vec![object("after-close")]).await.unwrap_err().to_string().contains("closed"));
    assert!(writer.stream().await.unwrap_err().to_string().contains("closed"));

    let mut second = BytesBufferWriter::default();
    writer.reset(Box::new(second.clone()));
    let mut recycled = object("fresh/recycled");
    recycled.reusable = true;
    writer.write(vec![directory("fresh/"), recycled]).await.unwrap();
    writer.reuse_blocks = true;
    let send = writer.stream().await.unwrap();
    send.send(object("fresh/report")).await.ok().unwrap();
    send.send(object("fresh/zebra")).await.ok().unwrap();
    drop(send);
    writer.close().await.unwrap();
    second.shutdown().await.unwrap();
    let data = second.0.lock().unwrap().clone();
    assert_eq!(read_all(&mut reader(data)).0.entries.names(), ["fresh/", "fresh/recycled", "fresh/report", "fresh/zebra"]);
}

#[tokio::test]
async fn a_bounded_stream_page_skips_hidden_entries_before_counting_the_next_object() {
    let delete = |name| versions(name, [version(name, 2, 200, true)]);
    let data = stream(vec![delete("photos/archived"), directory("photos/b/"), delete("photos/gone/"), object("photos/live"), object("photos/z")]).await;
    let mut cache = reader(data.clone());
    let only_objects = ReadFilter { incl_dirs: false, ..filter("photos/") };
    let (page, end) = cache.read_n(1, only_objects);
    assert!(end.is_none());
    assert_eq!(page.entries.names(), ["photos/live"]);
    assert_eq!(cache.next().unwrap().name, "photos/z");

    let mut cache = reader(data);
    let decoded_versions = ReadFilter { incl_versions: true, ..only_objects };
    let (page, end) = cache.read_n(-1, decoded_versions);
    assert_eq!(page.entries.names(), ["photos/gone/", "photos/live", "photos/z"]);
    assert!(end.as_ref().is_some_and(s3lite_errkit::is_stream_end));

    let data = stream(vec![directory("photos/a/"), delete("photos/b/"), delete("photos/c"), object("photos/live")]).await;
    let (page, _) = reader(data.clone()).read_n(-1, ReadFilter { incl_dirs: true, ..only_objects });
    assert_eq!(page.entries.names(), ["photos/a/", "photos/b/", "photos/live"]);
    let (objects, _) = reader(data).read_n(-1, only_objects);
    assert_eq!(objects.entries.names(), ["photos/live"]);
}

#[tokio::test]
async fn writing_a_block_or_flushing_the_output_keeps_the_first_persistence_failure() {
    let name = "archive/multipart";
    let mut many_parts = version(name, 1, 100, false);
    many_parts.parts = (1..=400).map(|number| ObjectPartInfo {
        number, size: 5 << 20, actual_size: 5 << 20, e_tag: format!("{number:032x}"), ..Default::default()
    }).collect();
    let entry = versions(name, [many_parts]);
    assert!(entry.metadata.len() > 16 << 10);
    let mut writer = new_metacache_writer(Box::new(OutputFailure::default()), 8 << 10);
    assert!(writer.write(vec![entry.clone()]).await.unwrap_err().to_string().contains("cache output write failed"));

    let mut writer = new_metacache_writer(Box::new(OutputFailure::default()), 8 << 10);
    let send = writer.stream().await.unwrap();
    send.send(entry).await.ok().unwrap();
    drop(send);
    assert!(writer.close().await.unwrap_err().to_string().contains("cache output write failed"));

    let mut writer = new_metacache_writer(Box::new(OutputFailure { fails_when_flushing: true }), 0);
    writer.write(vec![directory("stored/")]).await.unwrap();
    assert!(writer.close().await.unwrap_err().to_string().contains("cache output flush failed"));
}

#[tokio::test]
async fn closing_or_starting_an_entry_propagates_output_failure_at_the_compression_boundary() {
    const CHUNK: usize = 8 << 10;
    let almost_full = |remaining: usize| {
        let mut entries: Vec<_> = (0..8).map(|number| directory(&format!("{number}{}/", "m".repeat(998)))).collect();
        let prefix_size: usize = 1 + entries.iter().map(|entry| raw_entry(Vec::new(), &entry.name, &[]).len()).sum::<usize>();
        // At this length the final entry uses a two-byte string header: bool + header + name + empty bin header.
        let last = format!("y{}/", "n".repeat(CHUNK - remaining - prefix_size - 7));
        assert_eq!(prefix_size + raw_entry(Vec::new(), &last, &[]).len(), CHUNK - remaining);
        entries.push(directory(&last));
        entries
    };

    let mut closing = new_metacache_writer(Box::new(OutputFailure::default()), CHUNK);
    closing.write(almost_full(0)).await.unwrap();
    let error = closing.close().await.unwrap_err();
    assert_eq!(error.to_string(), "cache output write failed");

    // With no space the next record's flag flushes a block. With a byte left its name does.
    for remaining in [0, 1] {
        let mut writing = new_metacache_writer(Box::new(OutputFailure::default()), CHUNK);
        writing.write(almost_full(remaining)).await.unwrap();
        let error = writing.write(vec![directory("z/")]).await.unwrap_err();
        assert_eq!(error.to_string(), "cache output write failed");
    }
}
