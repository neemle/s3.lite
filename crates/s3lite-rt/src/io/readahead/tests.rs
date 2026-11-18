//! Read-ahead: blocks, errors, the end, a consumer that went away.
use super::*;
use crate::tests::support::{Script, Step};
use tokio::io::AsyncReadExt;

fn payload(length: usize) -> Vec<u8> {
    (0..length).map(|index| (index * 7 % 251) as u8).collect()
}

#[tokio::test]
async fn a_source_is_read_in_full_whatever_the_block_size() {
    for (buffers, size) in [(2, 1024), (3, 64), (0, 100_000)] {
        let source = payload(10_000);
        let mut ahead = ReadAhead::spawn_async(Script::owned(source.clone()), buffers, size);
        let mut got = Vec::new();
        ahead.read_to_end(&mut got).await.expect("whole source");
        assert_eq!(got, source, "buffers {buffers}, size {size}");
    }
}

#[tokio::test]
async fn a_small_destination_buffer_takes_one_block_in_pieces_and_the_end_is_sticky() {
    let mut ahead = ReadAhead::spawn_async(Script::data(b"abcdefgh"), 2, 8);
    let mut piece = [0u8; 3];
    assert_eq!(ahead.read(&mut piece).await.expect("first piece"), 3);
    assert_eq!(&piece, b"abc");
    assert_eq!(ahead.read(&mut piece).await.expect("second piece"), 3);
    assert_eq!(&piece, b"def");
    assert_eq!(ahead.read(&mut piece).await.expect("tail"), 2);
    assert_eq!(ahead.read(&mut piece).await.expect("end"), 0);
    assert_eq!(ahead.read(&mut piece).await.expect("still the end"), 0);
    assert_eq!(ahead.read(&mut []).await.expect("nothing asked"), 0);
}

#[tokio::test]
async fn an_empty_source_is_an_immediate_end() {
    let mut ahead = ReadAhead::spawn_async(Script::new(Vec::new()), 2, 16);
    let mut got = Vec::new();
    assert_eq!(ahead.read_to_end(&mut got).await.expect("end"), 0);
}

#[tokio::test]
async fn an_error_after_whole_blocks_follows_them() {
    let mut ahead = ReadAhead::spawn_async(Script::new(vec![Step::Data(&[1; 32]), Step::Fail("boom")]), 2, 16);
    let mut got = Vec::new();
    let error = ahead.read_to_end(&mut got).await.expect_err("source failure");
    assert_eq!(error.to_string(), "boom");
    assert_eq!(got.len(), 32);
    let mut after = [0u8; 4];
    assert_eq!(ahead.read(&mut after).await.expect("the failure was delivered once"), 0);
}

#[tokio::test]
async fn an_error_inside_a_block_delivers_the_bytes_before_it_first() {
    let mut ahead = ReadAhead::spawn_async(Script::new(vec![Step::Data(&[2; 20]), Step::Fail("late boom")]), 2, 16);
    let mut got = Vec::new();
    let error = ahead.read_to_end(&mut got).await.expect_err("source failure");
    assert_eq!(error.to_string(), "late boom");
    assert_eq!(got.len(), 20);
}

#[tokio::test]
async fn an_error_before_any_byte_is_the_only_thing_delivered() {
    let mut ahead = ReadAhead::spawn_async(Script::new(vec![Step::Fail("first read failed")]), 2, 16);
    let mut got = Vec::new();
    let error = ahead.read_to_end(&mut got).await.expect_err("source failure");
    assert_eq!(error.to_string(), "first read failed");
    assert!(got.is_empty());
}

#[tokio::test]
async fn the_reader_stops_when_nobody_listens_any_more() {
    let (sender, receiver) = mpsc::channel(1);
    drop(receiver);
    // returns instead of reading on: the consumer is gone
    pump_async(Script::data(b"abcdef"), sender, 4).await;
}

#[tokio::test]
async fn dropping_the_consumer_aborts_the_reader_task() {
    let ahead = ReadAhead::spawn_async(Script::owned(payload(1 << 20)), 2, 16);
    let abort = ahead.abort.clone().expect("an async reader has a task");
    drop(ahead);
    tokio::task::yield_now().await;
    assert!(abort.is_finished(), "the aborted reader task is gone");
}

#[tokio::test]
async fn a_blocking_source_is_read_on_its_own_thread_and_an_interrupted_read_is_retried() {
    let source = payload(5 * 1024 + 3);
    let mut script = vec![Step::Interrupt];
    script.push(Step::Data(Box::leak(source.clone().into_boxed_slice())));
    let mut ahead = ReadAhead::spawn_blocking(Script::new(script), 3, 1024);
    let mut got = Vec::new();
    ahead.read_to_end(&mut got).await.expect("whole source");
    assert_eq!(got, source);
}

#[tokio::test]
async fn a_blocking_source_error_follows_the_data_before_it() {
    let mut ahead = ReadAhead::spawn_blocking(Script::new(vec![Step::Data(&[1; 32]), Step::Fail("boom")]), 2, 16);
    let mut got = Vec::new();
    let error = ahead.read_to_end(&mut got).await.expect_err("source failure");
    assert_eq!(error.to_string(), "boom");
    assert_eq!(got.len(), 32);
}

#[tokio::test]
async fn an_empty_blocking_source_is_an_immediate_end() {
    let mut ahead = ReadAhead::spawn_blocking(Script::new(Vec::new()), 2, 16);
    let mut got = Vec::new();
    assert_eq!(ahead.read_to_end(&mut got).await.expect("end"), 0);
}

#[test]
fn the_blocking_reader_stops_when_nobody_listens_any_more() {
    let (sender, receiver) = mpsc::channel(1);
    drop(receiver);
    pump_blocking(Script::data(b"abcdef"), sender, 4);
}
