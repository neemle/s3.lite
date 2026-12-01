use super::*;
use anyhow::anyhow;
use std::io::{Cursor, ErrorKind, Read, Write};
use std::time::Duration;

#[test]
fn read_open_reads_the_announced_size_or_everything() {
    let mut reader = Cursor::new(b"hello world".to_vec());
    assert_eq!(read_open(&mut reader, Some(5)).unwrap(), b"hello");
    let mut reader = Cursor::new(b"hello world".to_vec());
    assert_eq!(read_open(&mut reader, None).unwrap(), b"hello world");
    // a file that is shorter than its announced size is an error
    let mut reader = Cursor::new(b"abc".to_vec());
    assert!(read_open(&mut reader, Some(10)).is_err());
    assert!(read_open(&mut Cursor::new(Vec::new()), Some(0)).unwrap().is_empty());
    assert!(read_open(&mut Cursor::new(Vec::new()), None).unwrap().is_empty());
}

#[tokio::test]
async fn into_result_unpacks_values_errors_and_a_dropped_sender() {
    use tokio::sync::oneshot;
    let (sender, receiver) = oneshot::channel();
    sender.send(Ioret { val: Some(5u8), err: None }).ok();
    assert_eq!(into_result(receiver.await).unwrap(), 5);
    let (sender, receiver) = oneshot::channel::<Ioret<u8>>();
    sender.send(Ioret { val: None, err: Some(anyhow!("work failed")) }).ok();
    assert_eq!(into_result(receiver.await).unwrap_err().to_string(), "work failed");
    // the work task vanished (for example because its runtime was shut down) without answering
    let (sender, receiver) = oneshot::channel::<Ioret<u8>>();
    drop(sender);
    assert_eq!(into_result(receiver.await).unwrap_err().to_string(), "work finished without a result");
}

struct FailingRead;
impl std::io::Read for FailingRead {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("device error"))
    }
}

#[test]
fn read_open_reports_read_errors_in_both_modes() {
    assert_eq!(read_open(&mut FailingRead, Some(4)).unwrap_err().to_string(), "device error");
    assert_eq!(read_open(&mut FailingRead, None).unwrap_err().to_string(), "device error");
}

#[test]
fn copy_aligned_reports_a_failing_direct_io_switch_and_skips_it_for_aligned_data() {
    let mut buffer = vec![0u8; 4096];
    let error = copy_with_alignment(&mut Vec::new(), &mut Cursor::new(vec![1u8; 100]), &mut buffer, 100, &mut || Err(anyhow!("fcntl failed"))).unwrap_err();
    assert_eq!(error.to_string(), "fcntl failed");
    let mut calls = 0;
    let n = copy_with_alignment(&mut Vec::new(), &mut Cursor::new(vec![1u8; 4096]), &mut buffer, 4096, &mut || {
        calls += 1;
        Ok(())
    })
    .unwrap();
    assert_eq!((n, calls), (4096, 0), "an aligned block is written with O_DIRECT still on");
}

#[test]
fn an_open_file_is_read_by_the_size_of_its_stat_and_both_failures_surface() {
    let path = std::env::temp_dir().join(format!("kernel-read-opened-{}", std::process::id()));
    std::fs::write(&path, b"hello").unwrap();
    let mut file = std::fs::File::open(&path).unwrap();
    let (data, state) = read_opened_file(&mut file, &mut |opened| opened.metadata()).unwrap();
    assert_eq!((data.as_slice(), state.len()), (b"hello".as_slice(), 5));
    // fstat fails
    let mut file = std::fs::File::open(&path).unwrap();
    let error = read_opened_file(&mut file, &mut |_| Err(std::io::Error::other("fstat failed"))).unwrap_err();
    assert_eq!(error.to_string(), "fstat failed");
    std::fs::remove_file(&path).unwrap();
    // a directory has a size but cannot be read
    let mut directory = std::fs::File::open(std::env::temp_dir()).unwrap();
    assert!(read_opened_file(&mut directory, &mut |opened| opened.metadata()).is_err());
}

#[test]
fn a_wait_pipe_drains_a_large_write_in_smaller_reads_and_signals_eof() {
    let (mut reader, mut writer) = wait_pipe();
    std::thread::scope(|scope| {
        let producer = scope.spawn(move || {
            let empty = writer.write(b"");
            let written = writer.write_all(b"archive");
            let flushed = writer.flush();
            writer.close_with_error(None).unwrap();
            writer.close_with_error(Some(anyhow!("late producer error"))).unwrap();
            assert_eq!(empty.unwrap(), 0);
            written.unwrap();
            flushed.unwrap();
            assert_eq!(writer.write(b"late write").unwrap_err().kind(), ErrorKind::BrokenPipe);
        });
        let mut first = [0; 3];
        reader.read_exact(&mut first).unwrap();
        assert_eq!(&first, b"arc");
        let mut rest = Vec::new();
        reader.read_to_end(&mut rest).unwrap();
        assert_eq!(rest, b"hive");
        reader.close_with_error(None).unwrap();
        producer.join().unwrap();
    });
}

#[test]
fn canceling_a_wait_pipe_reports_the_reason_to_a_partly_drained_writer() {
    let (mut reader, mut writer) = wait_pipe();
    std::thread::scope(|scope| {
        let producer = scope.spawn(move || {
            let written = writer.write(b"archive");
            writer.close_with_error(None).unwrap();
            let error = written.unwrap_err();
            assert_eq!(error.kind(), ErrorKind::BrokenPipe);
            assert_eq!(error.to_string(), "archive consumer stopped");
        });
        let mut first = [0; 2];
        reader.read_exact(&mut first).unwrap();
        assert_eq!(&first, b"ar");
        reader.close_with_error(Some(anyhow!("archive consumer stopped"))).unwrap();
        reader.close_with_error(Some(anyhow!("late consumer error"))).unwrap();
        let error = reader.read(&mut first).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::BrokenPipe);
        assert_eq!(error.to_string(), "archive consumer stopped");
        producer.join().unwrap();
    });
}

#[test]
fn a_plain_pipe_surfaces_the_first_close_on_either_end() {
    let (mut reader, mut writer) = io_pipe();
    writer.flush().unwrap();
    writer.close_with_error(Some(anyhow!("archive production failed"))).unwrap();
    writer.close().unwrap();
    let mut bytes = [0; 1];
    assert_eq!(reader.read(&mut bytes).unwrap_err().to_string(), "archive production failed");
    assert_eq!(writer.write(b"x").unwrap_err().kind(), ErrorKind::BrokenPipe);

    let (reader, mut writer) = io_pipe();
    reader.close().unwrap();
    let error = writer.write(b"x").unwrap_err();
    assert_eq!(error.kind(), ErrorKind::BrokenPipe);
    assert_eq!(error.to_string(), "io: read/write on closed pipe");
}

#[test]
fn wait_pipe_wrappers_forward_direct_io_to_the_shared_pipe() {
    let (reader, writer) = wait_pipe();
    std::thread::scope(|scope| {
        let writing = scope.spawn(move || {
            assert_eq!(writer.write_from(b"zip").unwrap(), 3);
            writer.close_with_error(None).unwrap();
        });
        let mut contents = [0; 8];
        let n = reader.read_into(&mut contents).unwrap();
        assert_eq!(&contents[..n], b"zip");
        assert_eq!(reader.read_into(&mut contents).unwrap(), 0);
        reader.close_with_error(None).unwrap();
        writing.join().unwrap();
    });
}

struct InterruptedOnce<R> {
    source: R,
    interrupted: bool,
}

impl<R: Read> Read for InterruptedOnce<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if !std::mem::replace(&mut self.interrupted, true) {
            return Err(ErrorKind::Interrupted.into());
        }
        self.source.read(buffer)
    }
}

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
    assert_eq!(super::copy(&mut pooled, &mut b"pooled scratch".as_slice()).unwrap(), 14);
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
