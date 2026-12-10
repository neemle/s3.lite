use super::*;

#[test]
fn copying_retries_interrupted_reads_and_distinguishes_short_input_and_disk_errors() {
    let mut interrupted = InterruptedOnce { source: b"first".as_slice(), interrupted: false };
    let mut copy = Vec::new();
    assert_eq!(io_copy_buffer(&mut copy, &mut interrupted, &mut [0; 2]).unwrap(), 5);
    assert_eq!(copy, b"first");

    let mut interrupted = InterruptedOnce { source: b"part".as_slice(), interrupted: false };
    let mut full = [0; 5];
    let (n, error) = io_read_full(&mut interrupted, &mut full);
    assert_eq!(n, 4);
    assert_eq!(&full[..n], b"part");
    assert_eq!(error.unwrap().to_string(), "unexpected EOF");
    let (n, error) = io_read_full(&mut interrupted, &mut full);
    assert_eq!(n, 0);
    assert_eq!(error.unwrap().to_string(), "EOF");
    assert_eq!(io_read_full(&mut FailingRead, &mut full).1.unwrap().to_string(), "device error");
    assert_eq!(io_copy_buffer(&mut copy, &mut FailingRead, &mut full).unwrap_err().to_string(), "device error");

    let mut pooled = Vec::new();
    assert_eq!(super::super::copy(&mut pooled, &mut b"pooled scratch".as_slice()).unwrap(), 14);
    assert_eq!(pooled, b"pooled scratch");
}

#[test]
fn skipping_prefix_bytes_preserves_the_tail_and_surfaces_read_failures() {
    let mut positioned = new_skip_reader(Box::new(Cursor::new(b"header:object")), 7);
    assert_eq!(positioned.read(&mut []).unwrap(), 0);
    let mut first = [0; 3];
    positioned.read_exact(&mut first).unwrap();
    assert_eq!(&first, b"obj");
    let mut tail = Vec::new();
    positioned.read_to_end(&mut tail).unwrap();
    assert_eq!(tail, b"ect");

    let mut short = new_skip_reader(Box::new(Cursor::new(b"head")), 5);
    assert_eq!(short.read(&mut [0; 8]).unwrap(), 0);
    let mut unavailable = new_skip_reader(Box::new(FailingRead), 8);
    assert_eq!(unavailable.read(&mut [0; 1]).unwrap_err().to_string(), "device error");
}

#[test]
fn a_large_skip_reuses_the_callers_buffer_and_limit_errors_preserve_their_cause() {
    let mut source = vec![b'h'; SMALL_BLOCK + 1];
    source.extend_from_slice(b"payload");
    let mut input = new_skip_reader(Box::new(Cursor::new(source)), (SMALL_BLOCK + 1) as i64);
    let mut output = vec![0; SMALL_BLOCK];
    let n = input.read(&mut output).unwrap();
    assert_eq!(&output[..n], b"payload");

    let mut skipped = new_skip_reader(Box::new(FailingRead), SMALL_BLOCK as i64);
    assert_eq!(skipped.read(&mut output).unwrap_err().to_string(), "device error");
    let mut limited = hard_limit_reader(Box::new(FailingRead), SMALL_BLOCK as i64);
    assert_eq!(limited.read(&mut output).unwrap_err().to_string(), "device error");
}

#[test]
fn flushing_a_writer_only_copy_adapter_reaches_its_buffered_writer() {
    let mut underlying = std::io::BufWriter::with_capacity(32, Vec::new());
    {
        let mut adapter = WriterOnly { writer: &mut underlying };
        adapter.write_all(b"multipart").unwrap();
        adapter.flush().unwrap();
    }
    assert_eq!(underlying.get_ref(), b"multipart");
    assert!(underlying.buffer().is_empty());
}

#[tokio::test(start_paused = true)]
async fn deadline_work_returns_its_result_and_cancels_a_timed_out_task() {
    use tokio::sync::oneshot;
    use tokio_util::sync::CancellationToken;

    let token = CancellationToken::new();
    let new_worker = new_deadline_worker(Duration::from_secs(10));
    new_worker.run(|| Ok(())).await.unwrap();
    let err = new_worker.run(|| Err(anyhow!("metadata unavailable"))).await.unwrap_err();
    assert_eq!(err.to_string(), "metadata unavailable");
    let bytes = with_deadline(token.clone(), Duration::from_secs(2), |_| async { Ok(4096) }).await.unwrap();
    assert_eq!(bytes, 4096);

    let (done, stopped) = oneshot::channel();
    let timeout = with_deadline(token.clone(), Duration::from_secs(2), |child| async move {
        child.cancelled().await;
        done.send(()).unwrap();
        Ok(8192)
    }).await.unwrap_err();
    assert_eq!(timeout.to_string(), "context deadline exceeded");
    stopped.await.unwrap();
    assert!(!token.is_cancelled());

    token.cancel();
    let err = with_deadline(token, Duration::from_secs(10), |_| async { Ok(1) }).await.unwrap_err();
    assert_eq!(err.to_string(), "context canceled");
}

#[tokio::test]
async fn a_deadline_writer_drains_the_ring_and_rejects_reuse_after_close() {
    use crate::domain::kernel::ringbuffer::{RbErr, new_buffer};

    let ring = new_buffer(8);
    let mut writer = new_deadline_writer(ring.write_closer(), Duration::from_secs(5));
    assert_eq!(writer.write_from(b"part").await.unwrap(), 4);
    let mut output = [0; 8];
    assert_eq!(ring.read_into(&mut output), (4, None));
    assert_eq!(&output[..4], b"part");
    writer.close().unwrap();
    assert_eq!(ring.read_into(&mut output), (0, Some(RbErr::EOF)));
    assert_eq!(writer.write_from(b"late").await.unwrap_err().to_string(), "we are closed");
}

#[tokio::test]
async fn a_deadline_writer_remembers_the_ring_error_after_the_consumer_stops() {
    use crate::domain::kernel::ringbuffer::{RbErr, new_buffer};

    let ring = new_buffer(8);
    let mut writer = new_deadline_writer(ring.write_closer(), Duration::from_secs(5));
    ring.close_with_error(Some(RbErr::Other("part destination failed".into())));
    for data in [b"first".as_slice(), b"retry".as_slice()] {
        assert_eq!(writer.write_from(data).await.unwrap_err().to_string(), "part destination failed");
    }
    assert_eq!(writer.close().unwrap_err().to_string(), "part destination failed");
}

#[tokio::test]
async fn a_deadline_writer_remembers_a_failed_blocking_worker() {
    struct FailingWriter;
    impl Write for FailingWriter {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            panic!("output writer panicked");
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl IoWriter for FailingWriter {}
    impl IoCloser for FailingWriter {
        fn close(&mut self) -> anyhow::Result<()> {
            Ok(())
        }
    }

    let mut writer = new_deadline_writer(Box::new(FailingWriter), Duration::from_secs(5));
    let failure = writer.write_from(b"archive page").await.unwrap_err().to_string();
    assert!(failure.contains("output writer panicked"), "{failure}");
    assert_eq!(writer.write_from(b"later page").await.unwrap_err().to_string(), failure);
}
