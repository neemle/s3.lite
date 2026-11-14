use s3lite_kernel::domain::kernel::ringbuffer::*;
use std::io::Write;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

fn read_all(rb: &RingBuffer, max: usize) -> (Vec<u8>, Option<RbErr>) {
    let mut buf = vec![0u8; max];
    let (n, e) = rb.Read(&mut buf);
    buf.truncate(n);
    (buf, e)
}

#[test]
fn write_then_read_in_order() {
    let rb = New(8);
    assert_eq!((rb.Capacity(), rb.Length(), rb.Free()), (8, 0, 8));
    assert!(rb.IsEmpty() && !rb.IsFull());
    assert_eq!(rb.Write(b"abc"), (3, None));
    assert_eq!((rb.Length(), rb.Free()), (3, 5));
    assert_eq!(read_all(&rb, 2), (b"ab".to_vec(), None));
    assert_eq!(read_all(&rb, 8), (b"c".to_vec(), None));
    assert!(rb.IsEmpty());
    assert_eq!(read_all(&rb, 8), (vec![], Some(ErrIsEmpty)));
}

#[test]
fn data_wraps_around_the_end_of_the_buffer() {
    let rb = New(8);
    assert_eq!(rb.Write(b"abcdef"), (6, None));
    assert_eq!(read_all(&rb, 4).0, b"abcd");
    assert_eq!(rb.Write(b"ghijk"), (5, None)); // wraps
    assert_eq!(rb.Length(), 7);
    assert_eq!(rb.Free(), 1);
    assert_eq!(rb.Bytes(Vec::new()), b"efghijk");
    assert_eq!(read_all(&rb, 16), (b"efghijk".to_vec(), None));
    assert_eq!(rb.Length(), 0);
}

#[test]
fn filling_the_buffer_exactly_marks_it_full() {
    let rb = New(4);
    assert_eq!(rb.Write(b"wxyz"), (4, None));
    assert!(rb.IsFull());
    assert!(!rb.IsEmpty());
    assert_eq!((rb.Length(), rb.Free()), (4, 0));
    assert_eq!(rb.Write(b"!"), (0, Some(ErrIsFull)));
    assert_eq!(rb.WriteByte(b'!'), Some(ErrIsFull));
    assert_eq!(rb.Bytes(Vec::new()), b"wxyz");
    assert_eq!(read_all(&rb, 8), (b"wxyz".to_vec(), None));
    assert!(!rb.IsFull());
    assert!(rb.IsEmpty());
}

#[test]
fn writing_more_than_the_free_space_is_partial() {
    let rb = New(4);
    assert_eq!(rb.Write(b"abcdef"), (4, Some(ErrTooMuchDataToWrite)));
    assert_eq!(read_all(&rb, 8).0, b"abcd");
    assert_eq!(rb.Write(b"12"), (2, None));
    assert_eq!(rb.Write(b"3456"), (2, Some(ErrTooMuchDataToWrite)));
}

#[test]
fn single_byte_operations() {
    let rb = New(2);
    assert_eq!(rb.ReadByte(), (0, Some(ErrIsEmpty)));
    assert_eq!(rb.WriteByte(1), None);
    assert_eq!(rb.TryWriteByte(2), None);
    assert!(rb.IsFull());
    assert_eq!(rb.TryWriteByte(3), Some(ErrIsFull));
    assert_eq!(rb.ReadByte(), (1, None));
    assert_eq!(rb.ReadByte(), (2, None));
    assert_eq!(rb.ReadByte(), (0, Some(ErrIsEmpty)));
    // wraps
    assert_eq!(rb.WriteByte(9), None);
    assert_eq!(rb.ReadByte(), (9, None));
}

#[test]
fn empty_slices_are_no_ops() {
    let rb = New(4);
    assert_eq!(rb.Write(b""), (0, None));
    assert_eq!(rb.TryWrite(b""), (0, None));
    let mut none: [u8; 0] = [];
    assert_eq!(rb.Read(&mut none), (0, None));
    assert_eq!(rb.TryRead(&mut none), (0, None));
    assert_eq!(rb.WriteString(""), (0, None));
    assert_eq!(rb.WriteString("hi"), (2, None));
    assert_eq!(rb.Bytes(Vec::new()), b"hi");
}

#[test]
fn try_variants_do_not_block() {
    let rb = New(4);
    assert_eq!(rb.TryWrite(b"abc"), (3, None));
    let mut buf = [0u8; 8];
    assert_eq!(rb.TryRead(&mut buf), (3, None));
    assert_eq!(&buf[..3], b"abc");
    assert_eq!(rb.TryRead(&mut buf), (0, Some(ErrIsEmpty)));
    assert_eq!(rb.TryWrite(b"12345"), (4, Some(ErrTooMuchDataToWrite)));
    assert_eq!(rb.TryWrite(b"x"), (0, Some(ErrIsFull)));
}

#[test]
fn bytes_reuses_a_large_enough_destination_and_does_not_consume() {
    let rb = NewBuffer(vec![0u8; 6]);
    assert_eq!(rb.Capacity(), 6);
    assert!(rb.Bytes(Vec::new()).is_empty());
    rb.Write(b"abcdef");
    let dst = Vec::with_capacity(32);
    let ptr = dst.as_ptr();
    let out = rb.Bytes(dst);
    assert_eq!(out, b"abcdef");
    assert_eq!(out.as_ptr(), ptr, "destination storage reused");
    assert_eq!(rb.Length(), 6, "Bytes does not consume");
    // too small a destination is replaced
    assert_eq!(rb.Bytes(Vec::with_capacity(1)), b"abcdef");
}

#[test]
fn close_writer_lets_the_reader_drain_then_reports_eof() {
    let rb = New(8);
    rb.Write(b"tail");
    rb.CloseWriter();
    assert_eq!(rb.Write(b"more"), (0, Some(ErrWriteOnClosed)));
    assert_eq!(rb.TryWrite(b"more"), (0, Some(ErrWriteOnClosed)));
    assert_eq!(rb.WriteByte(1), Some(ErrWriteOnClosed));
    assert_eq!(rb.TryWriteByte(1), Some(ErrWriteOnClosed));
    assert_eq!(read_all(&rb, 8), (b"tail".to_vec(), None));
    assert_eq!(read_all(&rb, 8), (vec![], Some(io_EOF)));
    let mut b = [0u8; 1];
    assert_eq!(rb.TryRead(&mut b), (0, Some(io_EOF)));
    assert_eq!(rb.ReadByte(), (0, Some(io_EOF)));
    assert_eq!(rb.Read(&mut []), (0, Some(io_EOF)));
}

#[test]
fn close_with_error_surfaces_that_error_everywhere() {
    let rb = New(8);
    rb.Write(b"data");
    rb.CloseWithError(Some(RbErr::Other("disk on fire".into())));
    let want = Some(RbErr::Other("disk on fire".into()));
    assert_eq!(rb.Read(&mut [0u8; 4]).1, want);
    assert_eq!(rb.ReadByte().1, want);
    assert_eq!(rb.Write(b"x"), (0, want.clone()));
    assert_eq!(rb.WriteByte(1), want);
    // the first error wins
    rb.CloseWithError(Some(RbErr::Other("second".into())));
    assert_eq!(rb.Read(&mut [0u8; 4]).1, want);
    // None means a clean EOF, but only when nothing else was recorded before
    let rb2 = New(2);
    rb2.CloseWithError(None);
    assert_eq!(rb2.ReadByte().1, Some(io_EOF));
}

#[test]
fn an_eof_can_be_replaced_by_a_real_error() {
    let rb = New(2);
    rb.CloseWriter();
    rb.CloseWithError(Some(RbErr::Other("late failure".into())));
    assert_eq!(rb.ReadByte().1, Some(RbErr::Other("late failure".into())));
}

#[test]
fn flush_reports_pending_data_when_not_blocking() {
    let rb = New(4);
    assert_eq!(rb.Flush(), None);
    rb.Write(b"ab");
    assert_eq!(rb.Flush(), Some(ErrIsNotEmpty));
    rb.CloseWithError(Some(RbErr::Other("broken".into())));
    assert_eq!(rb.Flush(), Some(RbErr::Other("broken".into())));
    let rb = New(4);
    rb.Write(b"ab");
    rb.CloseWriter();
    assert_eq!(rb.Flush(), Some(ErrIsNotEmpty), "EOF alone is not an error but data is still pending");
    read_all(&rb, 8);
    assert_eq!(rb.Flush(), None, "drained after EOF: flushed cleanly");
}

#[test]
fn reset_clears_data_and_errors() {
    let rb = New(4);
    rb.Write(b"abcd");
    rb.CloseWithError(Some(RbErr::Other("x".into())));
    rb.Reset();
    assert!(rb.IsEmpty() && !rb.IsFull());
    assert_eq!(rb.Write(b"ok"), (2, None));
    assert_eq!(read_all(&rb, 8), (b"ok".to_vec(), None));
}

#[test]
fn rb_err_display_texts() {
    let cases = [
        (ErrTooMuchDataToWrite, "too much data to write"),
        (ErrIsFull, "ringbuffer is full"),
        (ErrIsEmpty, "ringbuffer is empty"),
        (ErrIsNotEmpty, "ringbuffer is not empty"),
        (ErrAcquireLock, "unable to acquire lock"),
        (ErrWriteOnClosed, "write on closed ringbuffer"),
        (io_EOF, "EOF"),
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
    let rb = New(8);
    let mut wc = rb.WriteCloser();
    assert_eq!(wc.write(b"abc").unwrap(), 3);
    wc.flush().unwrap();
    // too much data: the io error carries the ring buffer error
    let e = wc.write(b"123456789").unwrap_err();
    assert_eq!(e.to_string(), "too much data to write");
    // buffer is not empty, so closing reports it
    assert_eq!(wc.Close().unwrap_err().to_string(), "ringbuffer is not empty");
    // writes after close are rejected
    assert_eq!(wc.write(b"x").unwrap_err().to_string(), "write on closed ringbuffer");
    read_all(&rb, 16);
    let rb2 = New(4);
    let mut wc2 = rb2.WriteCloser();
    wc2.write_all(b"ok").unwrap();
    read_all(&rb2, 4);
    wc2.Close().unwrap();
    assert_eq!(read_all(&rb2, 4), (vec![], Some(io_EOF)));
}

#[test]
fn blocking_reader_waits_for_a_writer() {
    let rb = New(8).SetBlocking(true);
    let reader = {
        let rb = rb.clone();
        std::thread::spawn(move || read_all(&rb, 8))
    };
    std::thread::sleep(Duration::from_millis(60));
    assert!(!reader.is_finished());
    rb.Write(b"hello");
    assert_eq!(reader.join().unwrap(), (b"hello".to_vec(), None));
}

#[test]
fn blocking_read_byte_waits_and_wakes_on_close() {
    let rb = New(2).SetBlocking(true);
    let waiter = {
        let rb = rb.clone();
        std::thread::spawn(move || rb.ReadByte())
    };
    std::thread::sleep(Duration::from_millis(50));
    rb.WriteByte(7);
    assert_eq!(waiter.join().unwrap(), (7, None));
    let waiter = {
        let rb = rb.clone();
        std::thread::spawn(move || rb.ReadByte())
    };
    std::thread::sleep(Duration::from_millis(50));
    rb.CloseWithError(Some(RbErr::Other("gone".into())));
    assert_eq!(waiter.join().unwrap(), (0, Some(RbErr::Other("gone".into()))));
}

#[test]
fn blocking_reader_sees_eof_when_the_writer_closes() {
    let rb = New(4).SetBlocking(true);
    let reader = {
        let rb = rb.clone();
        std::thread::spawn(move || read_all(&rb, 4))
    };
    std::thread::sleep(Duration::from_millis(50));
    rb.CloseWriter();
    assert_eq!(reader.join().unwrap(), (vec![], Some(io_EOF)));
}

#[test]
fn blocking_writer_streams_more_data_than_the_buffer_holds() {
    let rb = New(4).SetBlocking(true);
    let payload: Vec<u8> = (0..200u32).map(|i| (i % 251) as u8).collect();
    let writer = {
        let (rb, payload) = (rb.clone(), payload.clone());
        std::thread::spawn(move || {
            let r = rb.Write(&payload);
            rb.CloseWriter();
            r
        })
    };
    let mut got = Vec::new();
    loop {
        let (chunk, e) = read_all(&rb, 3);
        got.extend_from_slice(&chunk);
        if e == Some(io_EOF) {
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
    let rb = New(1).SetBlocking(true);
    assert_eq!(rb.WriteByte(1), None);
    let writer = {
        let rb = rb.clone();
        std::thread::spawn(move || rb.WriteByte(2))
    };
    std::thread::sleep(Duration::from_millis(50));
    assert!(!writer.is_finished());
    assert_eq!(rb.ReadByte(), (1, None));
    assert_eq!(writer.join().unwrap(), None);
    assert_eq!(rb.ReadByte(), (2, None));
}

#[test]
fn blocking_flush_waits_for_the_reader_and_reset_waits_for_active_readers() {
    let rb = New(4).SetBlocking(true);
    rb.Write(b"ab");
    let flusher = {
        let rb = rb.clone();
        std::thread::spawn(move || rb.Flush())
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
    rb.Reset();
    let (data, err) = reader.join().unwrap();
    assert!(data.is_empty());
    assert_eq!(err, Some(RbErr::Other("reset called".into())));
    assert!(rb.IsEmpty());
    assert_eq!(rb.Write(b"z"), (1, None));
}

#[tokio::test]
async fn with_cancel_closes_the_buffer_when_the_context_is_cancelled() {
    let rb = New(4);
    let ctx = CancellationToken::new();
    let same = rb.WithCancel(ctx.clone());
    assert!(Arc::ptr_eq(&rb, &same));
    ctx.cancel();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let (_, e) = rb.ReadByte();
        if e == Some(RbErr::Other("context canceled".into())) {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "cancel did not close the buffer");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(rb.Write(b"x").1, Some(RbErr::Other("context canceled".into())));
}

#[test]
fn two_threads_move_a_megabyte_through_a_small_blocking_buffer() {
    let rb = New(64).SetBlocking(true);
    let data: Vec<u8> = (0..1_000_000u32).map(|i| (i.wrapping_mul(31) >> 3) as u8).collect();
    let writer = {
        let (rb, data) = (rb.clone(), data.clone());
        std::thread::spawn(move || {
            for chunk in data.chunks(1000) {
                assert_eq!(rb.Write(chunk), (chunk.len(), None));
            }
            rb.CloseWriter();
        })
    };
    let mut got = Vec::with_capacity(data.len());
    loop {
        let (chunk, e) = read_all(&rb, 100);
        got.extend_from_slice(&chunk);
        if e == Some(io_EOF) {
            break;
        }
    }
    writer.join().unwrap();
    assert_eq!(got.len(), data.len());
    assert!(got == data, "stream corrupted");
}

#[test]
fn try_variants_wake_blocked_peers_in_blocking_mode() {
    let rb = New(2).SetBlocking(true);
    let reader = {
        let rb = rb.clone();
        std::thread::spawn(move || read_all(&rb, 4))
    };
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(rb.TryWrite(b"ab"), (2, None));
    assert_eq!(reader.join().unwrap(), (b"ab".to_vec(), None));

    let rb = New(1).SetBlocking(true);
    let byte_reader = {
        let rb = rb.clone();
        std::thread::spawn(move || rb.ReadByte())
    };
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(rb.TryWriteByte(5), None);
    assert_eq!(byte_reader.join().unwrap(), (5, None));

    // TryRead on a full blocking buffer wakes the writer waiting for space
    let rb = New(2).SetBlocking(true);
    rb.Write(b"xy");
    let writer = {
        let rb = rb.clone();
        std::thread::spawn(move || rb.Write(b"z"))
    };
    std::thread::sleep(Duration::from_millis(50));
    assert!(!writer.is_finished());
    let mut buf = [0u8; 1];
    assert_eq!(rb.TryRead(&mut buf), (1, None));
    assert_eq!(writer.join().unwrap(), (1, None));
}

#[test]
fn a_writer_blocked_on_a_full_buffer_gets_the_close_error() {
    let rb = New(2).SetBlocking(true);
    rb.Write(b"xy");
    let writer = {
        let rb = rb.clone();
        std::thread::spawn(move || rb.Write(b"more data than fits"))
    };
    std::thread::sleep(Duration::from_millis(50));
    assert!(!writer.is_finished());
    rb.CloseWithError(Some(RbErr::Other("peer gone".into())));
    let (n, e) = writer.join().unwrap();
    assert_eq!(n, 0);
    assert_eq!(e, Some(RbErr::Other("peer gone".into())));
}

#[test]
fn several_blocked_readers_are_released_by_one_write() {
    let rb = New(8).SetBlocking(true);
    let readers: Vec<_> = (0..3)
        .map(|_| {
            let rb = rb.clone();
            std::thread::spawn(move || rb.ReadByte())
        })
        .collect();
    let blocked_reader = {
        let rb = rb.clone();
        std::thread::spawn(move || read_all(&rb, 1))
    };
    std::thread::sleep(Duration::from_millis(80));
    rb.Write(b"abcd");
    let mut got: Vec<u8> = readers.into_iter().map(|h| h.join().unwrap().0).collect();
    got.extend(blocked_reader.join().unwrap().0);
    got.sort();
    assert_eq!(got, b"abcd");
}
