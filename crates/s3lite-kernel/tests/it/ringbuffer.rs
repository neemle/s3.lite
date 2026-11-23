//! `ringbuffer`: the bounded blocking byte pipe between the bitrot writer and the reader that stores the shard.
use s3lite_kernel::domain::kernel::ringbuffer::{RbErr, RingBuffer, new_buffer};
use s3lite_rt::io::IoCloser;
use base64::Engine as _;
use std::io::Write;
use std::time::Duration;

const PAUSE: Duration = Duration::from_millis(60);

fn read_some(ring: &RingBuffer, size: usize) -> (Vec<u8>, Option<RbErr>) {
    let mut buffer = vec![0u8; size];
    let (count, error) = ring.read_into(&mut buffer);
    buffer.truncate(count);
    (buffer, error)
}

#[test]
fn bytes_come_out_in_the_order_they_went_in() {
    let ring = new_buffer(4);
    assert_eq!(ring.write_from(b"abc"), (3, None));
    assert_eq!(read_some(&ring, 2), (b"ab".to_vec(), None));
    assert_eq!(ring.write_from(b"def"), (3, None), "the free space wraps around the end of the buffer");
    assert_eq!(read_some(&ring, 16), (b"cdef".to_vec(), None));
}

#[test]
fn empty_reads_and_writes_do_nothing() {
    let ring = new_buffer(4);
    assert_eq!(ring.write_from(b""), (0, None));
    assert_eq!(ring.read_into(&mut []), (0, None));
    ring.close_with_error(None);
    assert_eq!(ring.read_into(&mut []), (0, Some(RbErr::EOF)));
}

#[test]
fn a_reader_waits_for_the_writer() {
    let ring = new_buffer(8);
    let reader = {
        let ring = ring.clone();
        std::thread::spawn(move || read_some(&ring, 8))
    };
    std::thread::sleep(PAUSE);
    assert!(!reader.is_finished());
    ring.write_from(b"late");
    assert_eq!(reader.join().unwrap(), (b"late".to_vec(), None));
}

#[test]
fn a_writer_waits_for_space_and_everything_arrives() {
    let ring = new_buffer(4);
    let writer = {
        let ring = ring.clone();
        std::thread::spawn(move || ring.write_from(b"0123456789"))
    };
    std::thread::sleep(PAUSE);
    assert!(!writer.is_finished(), "ten bytes do not fit into four");
    let mut received = Vec::new();
    while received.len() < 10 {
        received.extend(read_some(&ring, 3).0);
    }
    assert_eq!(received, b"0123456789");
    assert_eq!(writer.join().unwrap(), (10, None));
}

#[test]
fn eof_lets_the_reader_drain_first_and_then_closes_the_writer_out() {
    let ring = new_buffer(8);
    ring.write_from(b"tail");
    ring.close_with_error(None);
    assert_eq!(read_some(&ring, 2), (b"ta".to_vec(), None));
    assert_eq!(read_some(&ring, 8), (b"il".to_vec(), None));
    assert_eq!(read_some(&ring, 8), (Vec::new(), Some(RbErr::EOF)));
    assert_eq!(ring.write_from(b"x"), (0, Some(RbErr::WriteOnClosed)));
}

#[test]
fn a_real_error_drops_the_buffered_data_and_is_never_replaced() {
    let ring = new_buffer(8);
    ring.write_from(b"lost");
    ring.close_with_error(Some(RbErr::Other("disk gone".into())));
    assert_eq!(read_some(&ring, 8), (Vec::new(), Some(RbErr::Other("disk gone".into()))));
    assert_eq!(ring.write_from(b"x"), (0, Some(RbErr::Other("disk gone".into()))));
    ring.close_with_error(Some(RbErr::Other("another".into())));
    ring.close_with_error(None);
    assert_eq!(read_some(&ring, 8).1, Some(RbErr::Other("disk gone".into())));
}

#[test]
fn an_end_of_stream_is_replaced_by_a_later_error() {
    let ring = new_buffer(8);
    ring.close_with_error(None);
    ring.close_with_error(Some(RbErr::Other("late failure".into())));
    assert_eq!(read_some(&ring, 8).1, Some(RbErr::Other("late failure".into())));
}

#[test]
fn a_writer_that_waits_for_space_fails_when_the_buffer_is_closed() {
    let ring = new_buffer(2);
    let writer = {
        let ring = ring.clone();
        std::thread::spawn(move || ring.write_from(b"abcdef"))
    };
    std::thread::sleep(PAUSE);
    ring.close_with_error(Some(RbErr::Other("reader gone".into())));
    assert_eq!(writer.join().unwrap(), (2, Some(RbErr::Other("reader gone".into()))));
}

#[test]
fn the_write_closer_writes_and_waits_for_the_reader_when_closed() {
    let ring = new_buffer(4);
    let mut writer = ring.write_closer();
    writer.write_all(b"ab").unwrap();
    writer.flush().unwrap();
    let closer = std::thread::spawn(move || writer.close());
    std::thread::sleep(PAUSE);
    assert!(!closer.is_finished(), "the close waits until the data was read");
    assert_eq!(read_some(&ring, 8), (b"ab".to_vec(), None));
    closer.join().unwrap().unwrap();
    assert_eq!(read_some(&ring, 8), (Vec::new(), Some(RbErr::EOF)));
}

#[test]
fn closing_the_write_closer_fails_when_the_reader_gave_up() {
    let ring = new_buffer(4);
    let mut writer = ring.write_closer();
    writer.write_all(b"ab").unwrap();
    let closer = std::thread::spawn(move || writer.close());
    std::thread::sleep(PAUSE);
    ring.close_with_error(Some(RbErr::Other("store failed".into())));
    assert_eq!(closer.join().unwrap().unwrap_err().to_string(), "store failed");

    let mut writer = ring.write_closer();
    assert_eq!(writer.write(b"x").unwrap_err().to_string(), "store failed", "a write into the closed buffer fails");
}

#[test]
fn closing_the_write_closer_of_an_empty_buffer_is_immediate() {
    let ring = new_buffer(4);
    ring.write_closer().close().unwrap();
}

#[test]
fn error_texts() {
    assert_eq!(RbErr::WriteOnClosed.to_string(), "write on closed ringbuffer");
    assert_eq!(RbErr::EOF.to_string(), "EOF");
    assert_eq!(RbErr::Other("custom".into()).to_string(), "custom");
    let boxed: Box<dyn std::error::Error> = Box::new(RbErr::EOF);
    assert_eq!(boxed.to_string(), "EOF");
}
