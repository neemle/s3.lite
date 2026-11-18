use s3lite_kernel::domain::kernel::ringbuffer::*;
use std::io::Write;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

fn read_all(rb: &RingBuffer, max: usize) -> (Vec<u8>, Option<RbErr>) {
    let mut buffer = vec![0u8; max];
    let (n, e) = rb.read_into(&mut buffer);
    buffer.truncate(n);
    (buffer, e)
}

#[test]
fn write_then_read_in_order() {
    let rb = new(8);
    assert_eq!((rb.capacity(), rb.length(), rb.free()), (8, 0, 8));
    assert!(rb.is_blank() && !rb.is_full());
    assert_eq!(rb.write_from(b"abc"), (3, None));
    assert_eq!((rb.length(), rb.free()), (3, 5));
    assert_eq!(read_all(&rb, 2), (b"ab".to_vec(), None));
    assert_eq!(read_all(&rb, 8), (b"c".to_vec(), None));
    assert!(rb.is_blank());
    assert_eq!(read_all(&rb, 8), (vec![], Some(ERR_IS_EMPTY)));
}

#[test]
fn data_wraps_around_the_end_of_the_buffer() {
    let rb = new(8);
    assert_eq!(rb.write_from(b"abcdef"), (6, None));
    assert_eq!(read_all(&rb, 4).0, b"abcd");
    assert_eq!(rb.write_from(b"ghijk"), (5, None)); // wraps
    assert_eq!(rb.length(), 7);
    assert_eq!(rb.free(), 1);
    assert_eq!(rb.bytes(Vec::new()), b"efghijk");
    assert_eq!(read_all(&rb, 16), (b"efghijk".to_vec(), None));
    assert_eq!(rb.length(), 0);
}

#[test]
fn filling_the_buffer_exactly_marks_it_full() {
    let rb = new(4);
    assert_eq!(rb.write_from(b"wxyz"), (4, None));
    assert!(rb.is_full());
    assert!(!rb.is_blank());
    assert_eq!((rb.length(), rb.free()), (4, 0));
    assert_eq!(rb.write_from(b"!"), (0, Some(ERR_IS_FULL)));
    assert_eq!(rb.write_byte(b'!'), Some(ERR_IS_FULL));
    assert_eq!(rb.bytes(Vec::new()), b"wxyz");
    assert_eq!(read_all(&rb, 8), (b"wxyz".to_vec(), None));
    assert!(!rb.is_full());
    assert!(rb.is_blank());
}

#[test]
fn writing_more_than_the_free_space_is_partial() {
    let rb = new(4);
    assert_eq!(rb.write_from(b"abcdef"), (4, Some(ERR_TOO_MUCH_DATA_TO_WRITE)));
    assert_eq!(read_all(&rb, 8).0, b"abcd");
    assert_eq!(rb.write_from(b"12"), (2, None));
    assert_eq!(rb.write_from(b"3456"), (2, Some(ERR_TOO_MUCH_DATA_TO_WRITE)));
}

#[test]
fn bytes_reuses_a_large_enough_destination_and_does_not_consume() {
    let rb = new_buffer(vec![0u8; 6]);
    assert_eq!(rb.capacity(), 6);
    assert!(rb.bytes(Vec::new()).is_empty());
    rb.write_from(b"abcdef");
    let destination = Vec::with_capacity(32);
    let ptr = destination.as_ptr();
    let out = rb.bytes(destination);
    assert_eq!(out, b"abcdef");
    assert_eq!(out.as_ptr(), ptr, "destination storage reused");
    assert_eq!(rb.length(), 6, "Bytes does not consume");
    // too small a destination is replaced
    assert_eq!(rb.bytes(Vec::with_capacity(1)), b"abcdef");
}

#[test]
fn close_with_error_surfaces_that_error_everywhere() {
    let rb = new(8);
    rb.write_from(b"data");
    rb.close_with_error(Some(RbErr::Other("disk on fire".into())));
    let want = Some(RbErr::Other("disk on fire".into()));
    assert_eq!(rb.read_into(&mut [0u8; 4]).1, want);
    assert_eq!(rb.read_byte().1, want);
    assert_eq!(rb.write_from(b"x"), (0, want.clone()));
    assert_eq!(rb.write_byte(1), want);
    // the first error wins
    rb.close_with_error(Some(RbErr::Other("second".into())));
    assert_eq!(rb.read_into(&mut [0u8; 4]).1, want);
    // None means a clean EOF, but only when nothing else was recorded before
    let rb2 = new(2);
    rb2.close_with_error(None);
    assert_eq!(rb2.read_byte().1, Some(IO_EOF));
}

#[test]
fn an_eof_can_be_replaced_by_a_real_error() {
    let rb = new(2);
    rb.close_writer();
    rb.close_with_error(Some(RbErr::Other("late failure".into())));
    assert_eq!(rb.read_byte().1, Some(RbErr::Other("late failure".into())));
}

#[test]
fn flush_reports_pending_data_when_not_blocking() {
    let rb = new(4);
    assert_eq!(rb.flush_pending(), None);
    rb.write_from(b"ab");
    assert_eq!(rb.flush_pending(), Some(ERR_IS_NOT_EMPTY));
    rb.close_with_error(Some(RbErr::Other("broken".into())));
    assert_eq!(rb.flush_pending(), Some(RbErr::Other("broken".into())));
    let rb = new(4);
    rb.write_from(b"ab");
    rb.close_writer();
    assert_eq!(rb.flush_pending(), Some(ERR_IS_NOT_EMPTY), "EOF alone is not an error but data is still pending");
    read_all(&rb, 8);
    assert_eq!(rb.flush_pending(), None, "drained after EOF: flushed cleanly");
}

#[test]
fn reset_clears_data_and_errors() {
    let rb = new(4);
    rb.write_from(b"abcd");
    rb.close_with_error(Some(RbErr::Other("x".into())));
    rb.reset();
    assert!(rb.is_blank() && !rb.is_full());
    assert_eq!(rb.write_from(b"ok"), (2, None));
    assert_eq!(read_all(&rb, 8), (b"ok".to_vec(), None));
}

#[test]
fn rb_err_display_texts() {
    let cases = [
        (ERR_TOO_MUCH_DATA_TO_WRITE, "too much data to write"),
        (ERR_IS_FULL, "ringbuffer is full"),
        (ERR_IS_EMPTY, "ringbuffer is empty"),
        (ERR_IS_NOT_EMPTY, "ringbuffer is not empty"),
        (ERR_ACQUIRE_LOCK, "unable to acquire lock"),
        (ERR_WRITE_ON_CLOSED, "write on closed ringbuffer"),
        (IO_EOF, "EOF"),
        (RbErr::Other("custom".into()), "custom"),
    ];
    for (e, text) in cases {
        assert_eq!(e.to_string(), text);
        let boxed: Box<dyn std::error::Error> = Box::new(e);
        assert_eq!(boxed.to_string(), text);
    }
}

#[test]
fn write_closer_adapter() {
    let rb = new(8);
    let mut wc = rb.write_closer();
    assert_eq!(wc.write(b"abc").unwrap(), 3);
    wc.flush().unwrap();
    // too much data: the io error carries the ring buffer error
    let e = wc.write(b"123456789").unwrap_err();
    assert_eq!(e.to_string(), "too much data to write");
    // buffer is not empty, so closing reports it
    assert_eq!(wc.close().unwrap_err().to_string(), "ringbuffer is not empty");
    // writes after close are rejected
    assert_eq!(wc.write(b"x").unwrap_err().to_string(), "write on closed ringbuffer");
    read_all(&rb, 16);
    let rb2 = new(4);
    let mut wc2 = rb2.write_closer();
    wc2.write_all(b"ok").unwrap();
    read_all(&rb2, 4);
    wc2.close().unwrap();
    assert_eq!(read_all(&rb2, 4), (vec![], Some(IO_EOF)));
}

#[test]
fn blocking_reader_waits_for_a_writer() {
    let rb = new(8).set_blocking(true);
    let reader = {
        let rb = rb.clone();
        std::thread::spawn(move || read_all(&rb, 8))
    };
    std::thread::sleep(Duration::from_millis(60));
    assert!(!reader.is_finished());
    rb.write_from(b"hello");
    assert_eq!(reader.join().unwrap(), (b"hello".to_vec(), None));
}

#[test]
fn blocking_read_byte_waits_and_wakes_on_close() {
    let rb = new(2).set_blocking(true);
    let waiter = {
        let rb = rb.clone();
        std::thread::spawn(move || rb.read_byte())
    };
    std::thread::sleep(Duration::from_millis(50));
    rb.write_byte(7);
    assert_eq!(waiter.join().unwrap(), (7, None));
    let waiter = {
        let rb = rb.clone();
        std::thread::spawn(move || rb.read_byte())
    };
    std::thread::sleep(Duration::from_millis(50));
    rb.close_with_error(Some(RbErr::Other("gone".into())));
    assert_eq!(waiter.join().unwrap(), (0, Some(RbErr::Other("gone".into()))));
}

#[test]
fn blocking_reader_sees_eof_when_the_writer_closes() {
    let rb = new(4).set_blocking(true);
    let reader = {
        let rb = rb.clone();
        std::thread::spawn(move || read_all(&rb, 4))
    };
    std::thread::sleep(Duration::from_millis(50));
    rb.close_writer();
    assert_eq!(reader.join().unwrap(), (vec![], Some(IO_EOF)));
}

#[test]
fn blocking_writer_streams_more_data_than_the_buffer_holds() {
    let rb = new(4).set_blocking(true);
    let payload: Vec<u8> = (0..200u32).map(|i| (i % 251) as u8).collect();
    let writer = {
        let (rb, payload) = (rb.clone(), payload.clone());
        std::thread::spawn(move || {
            let r = rb.write_from(&payload);
            rb.close_writer();
            r
        })
    };
    let mut got = Vec::new();
    loop {
        let (chunk, e) = read_all(&rb, 3);
        got.extend_from_slice(&chunk);
        if e == Some(IO_EOF) {
            break;
        }
        assert_eq!(e, None);
    }
    let (n, e) = writer.join().unwrap();
    assert_eq!((n, e), (200, None));
    assert_eq!(got, payload);
}

#[test]
fn blocking_write_byte_waits_for_space() {
    let rb = new(1).set_blocking(true);
    assert_eq!(rb.write_byte(1), None);
    let writer = {
        let rb = rb.clone();
        std::thread::spawn(move || rb.write_byte(2))
    };
    std::thread::sleep(Duration::from_millis(50));
    assert!(!writer.is_finished());
    assert_eq!(rb.read_byte(), (1, None));
    assert_eq!(writer.join().unwrap(), None);
    assert_eq!(rb.read_byte(), (2, None));
}

#[test]
fn blocking_flush_waits_for_the_reader_and_reset_waits_for_active_readers() {
    let rb = new(4).set_blocking(true);
    rb.write_from(b"ab");
    let flusher = {
        let rb = rb.clone();
        std::thread::spawn(move || rb.flush_pending())
    };
    std::thread::sleep(Duration::from_millis(50));
    assert!(!flusher.is_finished());
    assert_eq!(read_all(&rb, 8).0, b"ab");
    assert_eq!(flusher.join().unwrap(), None);

    // Reset wakes a blocked reader with an error, waits until it left, then clears
    let reader = {
        let rb = rb.clone();
        std::thread::spawn(move || read_all(&rb, 4))
    };
    std::thread::sleep(Duration::from_millis(50));
    rb.reset();
    let (data, error) = reader.join().unwrap();
    assert!(data.is_empty());
    assert_eq!(error, Some(RbErr::Other("reset called".into())));
    assert!(rb.is_blank());
    assert_eq!(rb.write_from(b"z"), (1, None));
}

#[tokio::test]
async fn with_cancel_closes_the_buffer_when_the_context_is_cancelled() {
    let rb = new(4);
    let ctx = CancellationToken::new();
    let same = rb.with_cancel(ctx.clone());
    assert!(Arc::ptr_eq(&rb, &same));
    ctx.cancel();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let (_, e) = rb.read_byte();
        if e == Some(RbErr::Other("context canceled".into())) {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "cancel did not close the buffer");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(rb.write_from(b"x").1, Some(RbErr::Other("context canceled".into())));
}

#[test]
fn two_threads_move_a_megabyte_through_a_small_blocking_buffer() {
    let rb = new(64).set_blocking(true);
    let data: Vec<u8> = (0..1_000_000u32).map(|i| (i.wrapping_mul(31) >> 3) as u8).collect();
    let writer = {
        let (rb, data) = (rb.clone(), data.clone());
        std::thread::spawn(move || {
            for chunk in data.chunks(1000) {
                assert_eq!(rb.write_from(chunk), (chunk.len(), None));
            }
            rb.close_writer();
        })
    };
    let mut got = Vec::with_capacity(data.len());
    loop {
        let (chunk, e) = read_all(&rb, 100);
        got.extend_from_slice(&chunk);
        if e == Some(IO_EOF) {
            break;
        }
    }
    writer.join().unwrap();
    assert_eq!(got.len(), data.len());
    assert!(got == data, "stream corrupted");
}

#[test]
fn a_writer_blocked_on_a_full_buffer_gets_the_close_error() {
    let rb = new(2).set_blocking(true);
    rb.write_from(b"xy");
    let writer = {
        let rb = rb.clone();
        std::thread::spawn(move || rb.write_from(b"more data than fits"))
    };
    std::thread::sleep(Duration::from_millis(50));
    assert!(!writer.is_finished());
    rb.close_with_error(Some(RbErr::Other("peer gone".into())));
    let (n, e) = writer.join().unwrap();
    assert_eq!(n, 0);
    assert_eq!(e, Some(RbErr::Other("peer gone".into())));
}

#[test]
fn several_blocked_readers_are_released_by_one_write() {
    let rb = new(8).set_blocking(true);

    let blocked_reader = {
        let rb = rb.clone();
        std::thread::spawn(move || read_all(&rb, 1))
    };
    std::thread::sleep(Duration::from_millis(80));
    rb.write_from(b"abcd");
    let mut got: Vec<u8> = (0..3)
        .map(|_| {
            let rb = rb.clone();
            std::thread::spawn(move || rb.read_byte())
        })
        .map(|h| h.join().unwrap().0)
        .collect();
    got.extend(blocked_reader.join().unwrap().0);
    got.sort();
    assert_eq!(got, b"abcd");
}
