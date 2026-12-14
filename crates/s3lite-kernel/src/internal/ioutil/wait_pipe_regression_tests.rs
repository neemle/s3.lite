use super::{IoPipeReader, io_pipe};
use std::io::ErrorKind;
use std::time::Duration;

#[test]
fn a_second_writer_sees_reader_close_before_the_first_writer_has_cleared_its_bytes() {
    let (reader, writer) = io_pipe();

    // The first writer published its bytes and is still parked in its condition wait.
    {
        let mut pipe = writer.pipe.0.lock();
        pipe.data = b"first chunk".to_vec();
        pipe.has_data = true;
    }
    reader.close_with_error(Some(anyhow::anyhow!("archive closed"))).unwrap();

    std::thread::scope(|scope| {
        let (result, received) = std::sync::mpsc::channel();
        let writer = &writer;
        let second = scope.spawn(move || result.send(writer.write_from(b"next chunk")).unwrap());
        let outcome = received.recv_timeout(Duration::from_secs(2));
        // Release old implementations that incorrectly wait for the first writer.
        writer.close().unwrap();
        second.join().unwrap();
        let error = outcome.expect("a closed reader must release the writer").unwrap_err();
        assert_eq!(error.kind(), ErrorKind::BrokenPipe);
        assert_eq!(error.to_string(), "archive closed");
    });
}

#[test]
fn writer_close_releases_the_queued_write_and_leaves_the_published_bytes_readable() {
    use std::time::Instant;

    struct EndRead<'a>(&'a IoPipeReader);
    impl Drop for EndRead<'_> {
        fn drop(&mut self) {
            let _ = self.0.close();
        }
    }

    let (reader, writer) = io_pipe();
    std::thread::scope(|scope| {
        let _end_read = EndRead(&reader);
        let first = scope.spawn(|| writer.write_from(b"first"));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !writer.pipe.0.lock().has_data {
            assert!(Instant::now() < deadline, "the first writer did not publish its bytes");
            std::thread::yield_now();
        }

        let (result, queued) = std::sync::mpsc::channel();
        let queued_writer = &writer;
        scope.spawn(move || result.send(queued_writer.write_from(b"second")).unwrap());
        let deadline = Instant::now() + Duration::from_secs(5);
        while writer.pipe.1.notify_all() < 2 {
            assert!(Instant::now() < deadline, "both writers did not reach the pipe wait");
            std::thread::sleep(Duration::from_millis(1));
        }

        writer.close().unwrap();
        assert_eq!(queued.recv_timeout(Duration::from_secs(5)).unwrap().unwrap_err().kind(), ErrorKind::BrokenPipe);
        let mut bytes = [0; 5];
        assert_eq!(reader.read_into(&mut bytes).unwrap(), bytes.len());
        assert_eq!(&bytes, b"first");
        assert_eq!(reader.read_into(&mut bytes).unwrap(), 0);
        assert_eq!(first.join().unwrap().unwrap(), bytes.len());
    });
}

#[test]
fn a_wait_group_holds_its_waiter_until_the_last_entry_is_done() {
    let group = super::SyncWaitGroup::default();
    group.add_entry(1);
    let held = group.clone();
    let (returned, waiter) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        held.wait();
        returned.send(()).unwrap();
    });
    // A notification wakes someone only when the waiter is parked on the group, and leaves its count as it was. The second
    // one that finds it parked proves that a woken waiter looks at the count again and goes back to wait.
    for _ in 0..2 {
        while group.inner.1.notify_all() == 0 {
            assert_eq!(waiter.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty), "an entry is still outstanding");
            std::thread::yield_now();
        }
    }

    group.done();

    waiter.recv_timeout(Duration::from_secs(60)).expect("the last entry releases the waiter");
}
