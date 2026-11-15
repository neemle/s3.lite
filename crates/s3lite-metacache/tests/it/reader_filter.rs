//! `metacacheReader::filter` (the cache-side listing: prefix, marker, delimiter, limit) and the in-process pipe that feeds a
//! reader from a writer task.
use super::common::*;
use s3lite_metacache::cmd::*;
use std::io::Read;
use tokio::io::AsyncWriteExt;

async fn tree() -> Vec<u8> {
    write_stream(vec![dir("x/"), live("x/a"), live("x/b"), deleted("x/c"), dir("y/"), live("y/z"), live("z")]).await
}

#[tokio::test]
async fn a_recursive_filter_returns_objects_up_to_the_limit() {
    env();
    let mut o = opts("b");
    o.Limit = 2;
    let (res, err) = reader(tree().await).filter(o);
    assert_eq!(names(&res.o), ["x/a", "x/b"]);
    assert!(err.is_none(), "more entries follow");
}

#[tokio::test]
async fn a_recursive_filter_stops_at_the_end_of_the_prefix_with_eof() {
    env();
    let mut o = opts("b");
    o.Prefix = "x/".to_string();
    o.Limit = 10;
    let (res, err) = reader(tree().await).filter(o);
    assert_eq!(names(&res.o), ["x/a", "x/b"], "the delete marker and the directories are left out");
    assert!(is_eof(&err.unwrap()));
}

#[tokio::test]
async fn a_recursive_filter_with_options_for_deleted_entries_and_directories() {
    env();
    let mut o = opts("b");
    o.Prefix = "x/".to_string();
    o.Limit = 10;
    o.InclDeleted = true;
    o.IncludeDirectories = true;
    let (res, _) = reader(tree().await).filter(o);
    assert_eq!(names(&res.o), ["x/", "x/a", "x/b", "x/c"]);
}

#[tokio::test]
async fn the_marker_starts_the_filter_at_the_first_entry_at_or_after_it() {
    env();
    let mut o = opts("b");
    o.Marker = "x/b".to_string();
    o.Limit = 10;
    let (res, _) = reader(tree().await).filter(o);
    assert_eq!(names(&res.o), ["x/b", "y/z", "z"]);
}

#[tokio::test]
async fn a_marker_or_prefix_past_the_last_entry_is_eof_with_nothing() {
    env();
    let mut o = opts("b");
    o.Marker = "zzz".to_string();
    let (res, err) = reader(tree().await).filter(o);
    assert!(res.o.is_empty());
    assert!(is_eof(&err.unwrap()));
    let mut p = opts("b");
    p.Prefix = "zzz".to_string();
    let (res, err) = reader(tree().await).filter(p);
    assert!(res.o.is_empty() && err.is_some());
}

#[tokio::test]
async fn a_delimited_listing_returns_the_entries_of_one_level() {
    env();
    let mut o = opts("b");
    o.Recursive = false;
    o.Separator = "/".to_string();
    o.IncludeDirectories = true;
    o.Limit = 10;
    let (res, err) = reader(tree().await).filter(o.clone());
    assert_eq!(names(&res.o), ["x/", "y/", "z"], "the top level: two common prefixes and one object");
    assert!(is_eof(&err.unwrap()), "the stream ended");

    o.Prefix = "x/".to_string();
    let (res, err) = reader(tree().await).filter(o.clone());
    assert_eq!(names(&res.o), ["x/", "x/a", "x/b"], "below x/: the delete marker is hidden");
    assert!(is_eof(&err.unwrap()), "y/ is past the prefix");

    o.IncludeDirectories = false;
    let (res, _) = reader(tree().await).filter(o);
    assert_eq!(names(&res.o), ["x/a", "x/b"]);
}

#[tokio::test]
async fn a_delimited_listing_stops_at_the_limit_without_eof() {
    env();
    let mut o = opts("b");
    o.Recursive = false;
    o.Separator = "/".to_string();
    o.IncludeDirectories = true;
    o.Limit = 1;
    let (res, err) = reader(tree().await).filter(o);
    assert_eq!(names(&res.o), ["x/"]);
    assert!(err.is_none(), "more entries exist, the caller resumes with a marker");
}

#[tokio::test]
async fn a_delimited_listing_of_deleted_entries_includes_them_on_request() {
    env();
    let mut o = opts("b");
    o.Recursive = false;
    o.Separator = "/".to_string();
    o.Prefix = "x/".to_string();
    o.InclDeleted = true;
    o.Limit = 10;
    let (res, _) = reader(tree().await).filter(o);
    assert_eq!(names(&res.o), ["x/a", "x/b", "x/c"]);
}

#[test]
fn a_pipe_carries_bytes_from_the_writer_to_a_blocking_reader_and_ends_with_eof() {
    let (mut r, mut w) = ioPipe();
    let t = std::thread::spawn(move || {
        let mut out = Vec::new();
        r.read_to_end(&mut out).map(|_| out)
    });
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        // more than the pipe capacity (256 KiB): the writer waits for the reader
        let payload: Vec<u8> = (0..700_000u32).map(|i| (i % 251) as u8).collect();
        w.write_all(&payload).await.unwrap();
        w.CloseWithError(None);
        let got = tokio::task::spawn_blocking(move || t.join().unwrap()).await.unwrap().unwrap();
        assert_eq!(got, payload);
    });
}

#[test]
fn a_writer_error_reaches_the_reader_after_the_buffered_bytes() {
    let (mut r, mut w) = ioPipe();
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        w.write_all(b"abc").await.unwrap();
    });
    w.CloseWithError(Some(anyhow::anyhow!("walk failed")));
    let mut buf = [0u8; 8];
    assert_eq!(r.read(&mut buf).unwrap(), 3);
    assert_eq!(&buf[..3], b"abc");
    let e = r.read(&mut buf).unwrap_err();
    assert!(e.to_string().contains("walk failed"), "{}", e);
}

#[test]
fn a_closed_reader_fails_both_sides() {
    let (r, mut w) = ioPipe();
    r.CloseWithError(None);
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let e = w.write_all(b"x").await.unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::BrokenPipe);
    });
    let mut r2 = r.clone();
    let mut buf = [0u8; 1];
    assert_eq!(r2.read(&mut buf).unwrap_err().kind(), std::io::ErrorKind::BrokenPipe);
}

#[test]
fn a_write_after_the_writer_was_closed_fails_and_a_zero_length_read_returns_zero() {
    let (mut r, mut w) = ioPipe();
    w.CloseWithError(None);
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        assert_eq!(w.write_all(b"x").await.unwrap_err().kind(), std::io::ErrorKind::BrokenPipe);
    });
    assert_eq!(r.read(&mut []).unwrap(), 0);
    let mut buf = [0u8; 4];
    assert_eq!(r.read(&mut buf).unwrap(), 0, "a closed, drained pipe reads EOF");
}
