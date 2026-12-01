use super::{new_buffer, RbErr, RingBuffer};
use std::io::ErrorKind;

#[test]
fn closing_a_writer_waits_until_pending_bytes_have_been_read() {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let ring = new_buffer(4);
    struct EndRead<'a>(&'a RingBuffer);
    impl Drop for EndRead<'_> {
        fn drop(&mut self) {
            self.0.close_with_error(Some(RbErr::Other("test reader exited".into())));
        }
    }
    let mut writer = ring.write_closer();
    writer.write_all(b"data").unwrap();
    let (closed, done) = mpsc::channel();

    std::thread::scope(|scope| {
        let _end_read = EndRead(&ring);
        scope.spawn(move || closed.send(writer.close()).unwrap());
        let deadline = Instant::now() + Duration::from_secs(5);
        while ring.state.lock().closed.is_none() {
            assert!(Instant::now() < deadline, "the writer did not begin closing");
            std::thread::yield_now();
        }

        assert!(matches!(done.try_recv(), Err(mpsc::TryRecvError::Empty)));
        let mut bytes = [0; 4];
        assert_eq!(ring.read_into(&mut bytes), (4, None));
        assert_eq!(&bytes, b"data");
        assert_eq!(ring.read_into(&mut bytes), (0, Some(RbErr::EOF)));
        done.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
    });
}

#[test]
fn the_ring_drains_queued_bytes_after_the_writer_closes() {
    let ring = new_buffer(3);
    assert_eq!(ring.read_into(&mut []), (0, None));
    let mut writer = ring.write_closer();
    std::thread::scope(|scope| {
        let writer = scope.spawn(move || {
            let write = writer.write_all(b"multipart");
            let flush = writer.flush();
            writer.close().unwrap();
            write.unwrap();
            flush.unwrap();
            let error = writer.write(b"extra").unwrap_err();
            assert_eq!(error.kind(), ErrorKind::Other);
            assert_eq!(error.get_ref().unwrap().downcast_ref(), Some(&RbErr::WriteOnClosed));
            assert_eq!(error.to_string(), "write on closed ringbuffer");
        });
        let mut all = Vec::new();
        let mut chunk = [0; 2];
        loop {
            let (read, end) = ring.read_into(&mut chunk);
            all.extend_from_slice(&chunk[..read]);
            if let Some(end) = end {
                assert_eq!(end, RbErr::EOF);
                assert_eq!(end.to_string(), "EOF");
                break;
            }
        }
        writer.join().unwrap();
        assert_eq!(all, b"multipart");
    });
}

#[test]
fn a_consumer_error_wakes_the_producer_and_takes_precedence_over_eof() {
    let ring = new_buffer(2);
    let cancellation = RbErr::Other("part checksumming failed".into());
    std::thread::scope(|scope| {
        let producer = ring.clone();
        let job = scope.spawn(move || producer.write_from(b"more than two bytes"));
        let mut first = [0; 1];
        assert_eq!(ring.read_into(&mut first), (1, None));
        assert_eq!(&first, b"m");
        ring.close_with_error(Some(cancellation.clone()));
        let (accepted, error) = job.join().unwrap();
        assert!((2..=3).contains(&accepted));
        assert_eq!(error, Some(cancellation.clone()));
        assert_eq!(ring.read_into(&mut first), (0, Some(cancellation.clone())));
        assert_eq!(ring.write_closer().close().unwrap_err().to_string(), "part checksumming failed");
    });

    let eof = new_buffer(4);
    assert_eq!(eof.write_from(b"data"), (4, None));
    eof.close_with_error(None);
    eof.close_with_error(Some(cancellation.clone()));
    assert_eq!(eof.read_into(&mut [0; 4]), (0, Some(cancellation)));
}
