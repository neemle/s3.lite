//! The cache stream reader against damaged and unusual streams: every read call after a failure, cuts at every place of an
//! entry, wrong element types, hostile nesting, and the entry that was peeked before another read call.
use anyhow::anyhow;
use crate::common::{FALSE, TRUE, VERSION2, deleted, dir, is_eof, live, names, raw_stream, reader, s2_of, write_stream};
use s3lite_metacache::cmd::{MetacacheReader, ReadFilter};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

fn filter(prefix: &str) -> ReadFilter<'_> {
    ReadFilter { incl_deleted: true, incl_dirs: true, incl_versions: true, prefix }
}

/// One way to read from a reader; answers the error it failed with.
type Read = (&'static str, fn(&mut MetacacheReader) -> Option<String>);

fn error_text(error: Option<anyhow::Error>) -> Option<String> {
    error.map(|error| format!("{error:#}"))
}

const READS: [Read; 7] = [
    ("peek", |reader| error_text(reader.peek().err())),
    ("next", |reader| error_text(reader.next().err())),
    ("forward_to", |reader| error_text(reader.forward_to("zz").err())),
    ("read_n", |reader| error_text(reader.read_n(10, filter("")).1)),
    ("read_n with a prefix", |reader| error_text(reader.read_n(10, filter("a")).1)),
    ("read_fn", |reader| error_text(reader.read_fn(&mut |_| true).err())),
    ("skip", |reader| error_text(reader.skip(10).err())),
];

#[test]
fn every_read_call_keeps_answering_with_the_error_that_stopped_the_reader() {
    for (label, read) in READS {
        let mut reader = reader(s2_of(&[7, FALSE]));
        let first = read(&mut reader).unwrap_or_else(|| panic!("{label}: an unknown version is an error"));
        assert!(first.contains("Unknown version: 7"), "{label}: {first}");
        assert!(!reader.next_eof(), "{label}: this is not the end of the stream");
        for (again_label, again) in READS {
            let second = again(&mut reader).unwrap_or_else(|| panic!("{label}, then {again_label}: the reader stays failed"));
            assert!(second.contains("Unknown version: 7"), "{label}, then {again_label}: {second}");
        }
    }
}

#[test]
fn every_read_call_reports_the_end_of_a_finished_stream_again() {
    for (label, read) in READS {
        let mut reader = reader(s2_of(&raw_stream(&[], true)));
        assert!(reader.next_eof(), "{label}: an empty stream is at its end");
        let error = read(&mut reader).unwrap_or_else(|| panic!("{label}: nothing to read"));
        assert!(error.contains("EOF") && !error.contains("unexpected"), "{label}: {error}");
    }
}

/// Streams that stop in the middle of the second entry, and what the stop interrupts.
fn cut_streams() -> Vec<(&'static str, Vec<u8>)> {
    let mut streams = Vec::new();
    let first = raw_stream(&[("a", b"1")], false);
    let with = |tail: &[u8]| s2_of(&[first.clone(), tail.to_vec()].concat());
    streams.push(("no end marker", with(&[])));
    streams.push(("after the more marker", with(&[TRUE])));
    streams.push(("inside the name", with(&[TRUE, 0xa5, b'b', b'b'])));
    streams.push(("before the metadata", with(&[TRUE, 0xa1, b'b'])));
    streams.push(("inside the metadata", with(&[TRUE, 0xa1, b'b', 0xc4, 0x09, 1, 2])));
    streams
}

#[test]
fn a_stream_cut_anywhere_in_an_entry_fails_every_read_call_with_an_unexpected_eof() {
    for (cut, stream) in cut_streams() {
        for (label, read) in READS {
            let mut reader = reader(stream.clone());
            assert_eq!(reader.next().unwrap().name, "a", "the first entry is complete");
            let error = read(&mut reader).unwrap_or_else(|| panic!("{cut}, {label}: the cut must be noticed"));
            assert!(error.contains("unexpected EOF"), "{cut}, {label}: {error}");
        }
    }
}

#[test]
fn forwarding_to_a_name_whose_metadata_is_cut_fails() {
    let mut stream = raw_stream(&[("a", b"1")], false);
    stream.extend([TRUE, 0xa1, b'b', 0xc4, 0x09, 1, 2]);
    let mut reader = reader(s2_of(&stream));
    let error = reader.forward_to("b").unwrap_err();
    assert!(format!("{error:#}").contains("EOF"), "{error:#}");
    assert!(reader.peek().is_err(), "the reader stays failed");
}

#[test]
fn elements_of_the_wrong_type_are_errors_for_every_part_of_an_entry() {
    let streams: [(&str, Vec<u8>); 5] = [
        ("the version is not a number", vec![0xa1, b'x']),
        ("the more marker is not a bool", vec![VERSION2, 0x05]),
        ("the name is not a string", vec![VERSION2, TRUE, 0x05]),
        ("the metadata is not binary", vec![VERSION2, TRUE, 0xa1, b'a', 0xa1, b'm']),
        ("the metadata is cut by the end of the stream", vec![VERSION2, TRUE, 0xa1, b'a']),
    ];
    for (what, raw) in streams {
        for (label, read) in READS {
            let mut reader = reader(s2_of(&raw));
            assert!(read(&mut reader).is_some(), "{what}, {label}");
        }
    }
}

#[test]
fn metadata_nested_beyond_the_decoder_limit_is_an_error_when_it_is_skipped() {
    let mut stream = vec![VERSION2, TRUE, 0xa1, b'a'];
    stream.extend(std::iter::repeat_n(0x91u8, 2000)); // arrays of one element, 2000 levels deep
    stream.push(0xc0);
    stream.push(FALSE);
    let mut skipping = reader(s2_of(&stream));
    assert!(skipping.skip(1).is_err());
    let mut forwarding = reader(s2_of(&stream));
    assert!(forwarding.forward_to("zz").is_err());
}

async fn abc() -> Vec<u8> {
    write_stream(vec![live("a"), live("b"), live("c")]).await
}

#[tokio::test]
async fn a_peeked_entry_counts_for_skipping() {
    let mut reader = reader(abc().await);
    assert_eq!(reader.peek().unwrap().name, "a");
    reader.skip(2).unwrap();
    assert_eq!(reader.next().unwrap().name, "c", "the peeked entry and the next one were skipped");

    let mut reader = self::reader(abc().await);
    reader.skip(0).unwrap();
    reader.skip(-3).unwrap();
    assert_eq!(reader.next().unwrap().name, "a", "skipping nothing leaves the stream alone");
}

#[tokio::test]
async fn a_peeked_entry_is_visited_first_by_read_fn_and_returned_first_by_read_n() {
    let mut reader = reader(abc().await);
    reader.peek().unwrap();
    let mut seen = Vec::new();
    reader
        .read_fn(&mut |entry| {
            seen.push(entry.name);
            seen.len() < 2
        })
        .unwrap();
    assert_eq!(seen, ["a", "b"]);

    let mut reader = self::reader(abc().await);
    reader.peek().unwrap();
    let (entries, error) = reader.read_n(2, filter(""));
    assert!(error.is_none());
    assert_eq!(names(&entries.entries), ["a", "b"]);
}

#[tokio::test]
async fn a_peeked_entry_is_dropped_by_read_n_when_the_filter_hides_it() {
    let bytes = write_stream(vec![dir("a/"), deleted("b"), live("c")]).await;
    let hide = ReadFilter { incl_deleted: false, incl_dirs: false, incl_versions: false, prefix: "" };

    let mut peeked_dir = reader(bytes.clone());
    peeked_dir.peek().unwrap();
    assert_eq!(names(&peeked_dir.read_n(1, hide).0.entries), ["c"], "the directory and the delete marker are hidden");

    let mut peeked_marker = reader(bytes);
    peeked_marker.forward_to("b").unwrap();
    assert_eq!(names(&peeked_marker.read_n(1, hide).0.entries), ["c"]);
}

#[tokio::test]
async fn read_n_hides_object_directories_that_are_delete_markers_unless_versions_are_wanted() {
    let bytes = write_stream(vec![live("a"), deleted("d/"), deleted("m"), live("e")]).await;
    let versions_hidden = ReadFilter { incl_deleted: true, incl_dirs: false, incl_versions: false, prefix: "" };
    assert_eq!(names(&reader(bytes.clone()).read_n(5, versions_hidden).0.entries), ["a", "m", "e"], "the object directory is hidden like a directory");
    let versions_shown = ReadFilter { incl_versions: true, ..versions_hidden };
    assert_eq!(names(&reader(bytes.clone()).read_n(5, versions_shown).0.entries), ["a", "d/", "m", "e"]);
    let deleted_hidden = ReadFilter { incl_deleted: false, ..versions_shown };
    assert_eq!(names(&reader(bytes).read_n(5, deleted_hidden).0.entries), ["a", "d/", "e"], "a delete marker is not listed without incl_deleted, an object directory is exempt");
}

#[tokio::test]
async fn read_n_with_a_prefix_that_the_first_entry_is_past_ends_in_eof() {
    let bytes = write_stream(vec![live("b1"), live("b2")]).await;
    let (entries, error) = reader(bytes).read_n(5, filter("a"));
    assert_eq!(entries.len(), 0);
    assert!(is_eof(&error.unwrap()), "the first entry is already past the prefix");
}
