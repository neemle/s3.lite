//! The `tokio::io` adapters and helpers of `crate::io`.
use super::support::{Script, Sink, Step};
use crate::io::{copy_n, read_all, read_full_or_end, BlockOnRead, BlockingRead};
use std::io::Read;
use tokio::io::AsyncReadExt;

#[tokio::test]
async fn read_all_returns_everything_until_the_end() {
    let mut script = Script::new(vec![Step::Data(b"one "), Step::Data(b"two")]);
    assert_eq!(read_all(&mut script).await.expect("whole stream"), b"one two");
    assert_eq!(read_all(&mut Script::new(Vec::new())).await.expect("empty stream"), b"");
}

#[tokio::test]
async fn read_all_reports_a_failing_source() {
    let mut script = Script::new(vec![Step::Data(b"x"), Step::Fail("source failed")]);
    assert_eq!(read_all(&mut script).await.expect_err("failure").to_string(), "source failed");
}

#[tokio::test]
async fn read_full_or_end_fills_the_buffer_or_reports_where_the_stream_ended() {
    let mut script = Script::new(vec![Step::Data(b"ab"), Step::Data(b"cdef")]);
    let mut buffer = [0u8; 5];
    assert_eq!(read_full_or_end(&mut script, &mut buffer).await.expect("full"), 5);
    assert_eq!(&buffer, b"abcde");
    assert_eq!(read_full_or_end(&mut script, &mut buffer).await.expect("short"), 1, "the stream ended inside the buffer");
    assert_eq!(read_full_or_end(&mut script, &mut buffer).await.expect("end"), 0, "a clean end before the first byte");
    assert_eq!(read_full_or_end(&mut script, &mut []).await.expect("empty buffer"), 0);
}

#[tokio::test]
async fn read_full_or_end_reports_a_failing_source() {
    let mut script = Script::new(vec![Step::Fail("source failed")]);
    let mut buffer = [0u8; 4];
    assert_eq!(read_full_or_end(&mut script, &mut buffer).await.expect_err("failure").to_string(), "source failed");
}

#[tokio::test]
async fn copy_n_copies_exactly_n_and_leaves_the_rest() {
    let mut script = Script::data(b"0123456789");
    let mut sink = Sink::default();
    let (copied, outcome) = copy_n(&mut sink, &mut script, 4).await;
    assert_eq!((copied, outcome.expect("copied")), (4, true));
    assert_eq!(sink.got, b"0123");
    assert_eq!(read_all(&mut script).await.expect("rest"), b"456789");
}

#[tokio::test]
async fn copy_n_copies_zero_bytes_without_touching_the_source() {
    let mut script = Script::data(b"abc");
    let (copied, outcome) = copy_n(&mut Sink::default(), &mut script, 0).await;
    assert_eq!((copied, outcome.expect("nothing to copy")), (0, true));
}

#[tokio::test]
async fn copy_n_reports_a_source_that_ends_early() {
    let mut sink = Sink::default();
    let (copied, outcome) = copy_n(&mut sink, &mut Script::data(b"abc"), 10).await;
    assert_eq!((copied, outcome.expect("short source")), (3, false));
    assert_eq!(sink.got, b"abc");
}

#[tokio::test]
async fn copy_n_reports_the_read_error_with_the_count_so_far() {
    let mut script = Script::new(vec![Step::Data(b"xy"), Step::Fail("source failed")]);
    let mut sink = Sink::default();
    let (copied, outcome) = copy_n(&mut sink, &mut script, 5).await;
    assert_eq!(copied, 2);
    assert_eq!(outcome.expect_err("read failure").to_string(), "source failed");
    assert_eq!(sink.got, b"xy");
}

#[tokio::test]
async fn copy_n_reports_the_write_error_with_the_count_so_far() {
    let mut script = Script::new(vec![Step::Data(b"abc"), Step::Data(b"def")]);
    let mut sink = Sink { fail_after: Some(3), ..Sink::default() };
    let (copied, outcome) = copy_n(&mut sink, &mut script, 6).await;
    assert_eq!(copied, 3);
    assert_eq!(outcome.expect_err("write failure").to_string(), "sink failed");
    assert_eq!(sink.got, b"abc");
}

#[tokio::test]
async fn blocking_read_serves_a_std_reader_inline_and_passes_its_error_on() {
    let mut reader = BlockingRead(Script::new(vec![Step::Data(b"hello"), Step::Fail("disk failed")]));
    let mut buffer = [0u8; 8];
    assert_eq!(reader.read(&mut buffer).await.expect("data"), 5);
    assert_eq!(&buffer[..5], b"hello");
    assert_eq!(reader.read(&mut buffer).await.expect_err("failure").to_string(), "disk failed");
    assert_eq!(reader.read(&mut buffer).await.expect("end"), 0);
}

#[test]
fn block_on_read_drives_an_async_reader_from_sync_code() {
    let mut reader = BlockOnRead(Script::new(vec![Step::Data(b"sync"), Step::Fail("walk failed")]));
    let mut buffer = [0u8; 8];
    assert_eq!(reader.read(&mut buffer).expect("data"), 4);
    assert_eq!(&buffer[..4], b"sync");
    assert_eq!(reader.read(&mut buffer).expect_err("failure").to_string(), "walk failed");
    assert_eq!(reader.read(&mut buffer).expect("end"), 0);
}
