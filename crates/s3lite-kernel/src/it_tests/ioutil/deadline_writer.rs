use crate::internal::ioutil::*;
use anyhow::anyhow;
use std::io::{Cursor, Read, Write};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use crate::it_tests::ioutil::rec::Rec;
use crate::it_tests::ioutil::reader_skip::tempdir;
use crate::it_tests::ioutil::close_pipe::{wd, work};
use crate::it_tests::ioutil::work_fn::WorkFn;
use crate::it_tests::ioutil::dw_sink::DwSink;

#[tokio::test]
async fn with_deadline_cancels_the_work_token_after_returning() {
    let seen = Arc::new(parking_lot::Mutex::new(None::<CancellationToken>));
    let test_seen = seen.clone();
    let entry = wd(
        CancellationToken::new(),
        Duration::from_millis(20),
        work(move |ctx| {
            *test_seen.lock() = Some(ctx);
            async {
                tokio::time::sleep(Duration::from_secs(30)).await;
                Ok(1)
            }
        }),
    )
    .await
    .unwrap_err();
    assert_eq!(entry.to_string(), "context deadline exceeded");
    assert!(seen.lock().as_ref().unwrap().is_cancelled(), "the work function is told to stop");
}

#[tokio::test]
async fn with_deadline_honors_the_parent_cancellation() {
    let parent = CancellationToken::new();
    let test_parent = parent.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        test_parent.cancel();
    });
    let entry = wd(
        parent,
        Duration::from_secs(30),
        work(|_| async {
            tokio::time::sleep(Duration::from_secs(30)).await;
            Ok(1)
        }),
    )
    .await
    .unwrap_err();
    assert_eq!(entry.to_string(), "context canceled");
}

#[tokio::test]
async fn a_panic_inside_the_deadline_work_becomes_an_error() {
    let before = DEADLINE_WORK_PANICS.load(Ordering::SeqCst);
    let panics: Vec<(WorkFn, &str)> = vec![
        (work(|_| async { panic!("work exploded") }), "panic in deadline-bounded work: work exploded"),
        (work(|_| async { panic!("{}", format!("formatted {}", 7)) }), "panic in deadline-bounded work: formatted 7"),
        (work(|_| async { std::panic::panic_any(5u32) }), "panic in deadline-bounded work: unknown panic"),
    ];
    for (f, want) in panics {
        let error = wd(CancellationToken::new(), Duration::from_secs(5), f).await.unwrap_err();
        assert_eq!(error.to_string(), want);
    }
    assert!(DEADLINE_WORK_PANICS.load(Ordering::SeqCst) >= before + 3);
    // the runtime and later calls are unaffected
    assert_eq!(wd(CancellationToken::new(), Duration::from_secs(5), work(|_| async { Ok(1) })).await.unwrap(), 1);
}

#[tokio::test]
async fn panic_stack_dumps_are_capped_but_errors_keep_coming() {
    for _ in 0..(MAX_DEADLINE_WORK_PANIC_STACKS + 3) {
        let error = wd(CancellationToken::new(), Duration::from_secs(5), work(|_| async { panic!("again") })).await.unwrap_err();
        assert_eq!(error.to_string(), "panic in deadline-bounded work: again");
    }
    assert!(DEADLINE_WORK_PANICS.load(Ordering::SeqCst) > MAX_DEADLINE_WORK_PANIC_STACKS);
}

#[tokio::test]
async fn deadline_worker_runs_blocking_closures() {
    let w = new_deadline_worker(Duration::from_secs(5));
    w.run(|| Ok(())).await.unwrap();
    assert_eq!(w.run(|| Err(anyhow!("job failed"))).await.unwrap_err().to_string(), "job failed");
    let slow = new_deadline_worker(Duration::from_millis(20));
    let run = slow.run(|| Ok(())).await;
    assert!(run.is_ok(), "an immediate closure finishes inside the deadline");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deadline_writer_enforces_per_write_deadlines_and_remembers_failures() {
    let rec = Rec::default();
    let mut w = new_deadline_writer(Box::new(DwSink { rec: rec.clone(), delay: Duration::ZERO }), Duration::from_secs(5));
    assert_eq!(w.write_from(b"abc").await.unwrap(), 3);
    assert_eq!(rec.bytes(), b"abc");
    w.close().unwrap();
    assert!(rec.closed.load(Ordering::SeqCst));
    assert_eq!(w.write_from(b"more").await.unwrap_err().to_string(), "we are closed", "no reuse after Close");

    // a write that takes longer than the deadline
    let slow = Rec::default();
    let mut w = new_deadline_writer(Box::new(DwSink { rec: slow.clone(), delay: Duration::from_millis(300) }), Duration::from_millis(40));
    assert_eq!(w.write_from(b"x").await.unwrap_err().to_string(), "context deadline exceeded");
    assert_eq!(w.write_from(b"y").await.unwrap_err().to_string(), "context deadline exceeded", "the error is sticky");

    // a failing sink and a failing close
    let mut w = new_deadline_writer(Box::new(DwSink { rec: Rec { fail_write: true, ..Default::default() }, delay: Duration::ZERO }), Duration::from_secs(5));
    assert_eq!(w.write_from(b"x").await.unwrap_err().to_string(), "disk full");
    let mut w = new_deadline_writer(Box::new(DwSink { rec: Rec { fail_close: true, ..Default::default() }, delay: Duration::ZERO }), Duration::from_secs(5));
    assert_eq!(w.close().unwrap_err().to_string(), "close failed");
    assert_eq!(w.write_from(b"x").await.unwrap_err().to_string(), "close failed", "the close error is remembered");
}

#[test]
fn io_closer_blanket_impls_cover_read_closers() {
    struct R(Cursor<Vec<u8>>, bool);
    impl Read for R {
        fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
            self.0.read(bytes)
        }
    }
    impl IoCloser for R {
        fn close(&mut self) -> anyhow::Result<()> {
            self.1 = true;
            Ok(())
        }
    }
    let mut io_read_closer: Box<dyn IoReadCloser> = Box::new(R(Cursor::new(b"ab".to_vec()), false));
    let mut text = String::new();
    io_read_closer.read_to_string(&mut text).unwrap();
    io_read_closer.close().unwrap();
    assert_eq!(text, "ab");
}

#[test]
fn writer_only_forwards_write_and_flush() {
    let mut sink = Vec::new();
    {
        let mut w = WriterOnly { writer: &mut sink };
        w.write_all(b"abc").unwrap();
        w.flush().unwrap();
    }
    assert_eq!(sink, b"abc");
}

#[test]
fn wait_pipe_reader_derefs_to_the_plain_pipe_reader() {
    let (value, w) = wait_pipe();
    // Close is the io_PipeReader method reached through Deref: it does not wait for the writer
    value.close().unwrap();
    assert_eq!(w.write_from(b"x").unwrap_err().kind(), std::io::ErrorKind::BrokenPipe);
    w.close_with_error(None).unwrap();
}

#[test]
fn skip_reader_with_a_large_read_buffer_skips_in_chunks() {
    let data: Vec<u8> = (0..150_000u32).map(|i| (i % 251) as u8).collect();
    let mut skip_reader = new_skip_reader(Box::new(Cursor::new(data.clone())), 100_000);
    let mut buffer = vec![0u8; 40_000];
    let n = skip_reader.read(&mut buffer).unwrap();
    assert_eq!(&buffer[..n], &data[100_000..100_000 + n]);
}

#[test]
fn append_file_reports_a_source_that_cannot_be_read() {
    let directory = tempdir("ioutil_append_dir");
    let destination = directory.join("dst");
    // a directory opens fine but reading it fails inside the copy
    assert!(append_file(destination.to_str().unwrap(), directory.to_str().unwrap(), false).is_err());
    std::fs::remove_dir_all(&directory).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_panicking_writer_is_reported_by_the_deadline_writer_and_does_not_poison_it() {
    struct Bomb;
    impl Write for Bomb {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            panic!("sink exploded");
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl IoWriter for Bomb {}
    impl IoCloser for Bomb {
        fn close(&mut self) -> anyhow::Result<()> {
            Ok(())
        }
    }
    let mut w = new_deadline_writer(Box::new(Bomb), Duration::from_secs(5));
    let error = w.write_from(b"x").await.unwrap_err().to_string();
    assert!(error.contains("panic"), "{error}");
    // the failure is remembered, later writes fail fast with the same error
    assert_eq!(w.write_from(b"y").await.unwrap_err().to_string(), error);
}

#[test]
fn copy_with_alignment_reports_a_failing_direct_io_switch_and_skips_it_for_aligned_data() {
    let mut buffer = vec![0u8; 4096];
    let error = copy_with_alignment(&mut Vec::new(), &mut Cursor::new(vec![1u8; 100]), &mut buffer, 100, &mut || Err(anyhow!("fcntl failed"))).unwrap_err();
    assert_eq!(error.to_string(), "fcntl failed");
    let mut calls = 0;
    let written = copy_with_alignment(&mut Vec::new(), &mut Cursor::new(vec![1u8; 4096]), &mut buffer, 4096, &mut || {
        calls += 1;
        Ok(())
    })
    .unwrap();
    assert_eq!((written, calls), (4096, 0), "an aligned block is written with O_DIRECT still on");
}
