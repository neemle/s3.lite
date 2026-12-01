use super::{DIRECTIO_ALIGN_SIZE, LARGE_BLOCK, MAX_DEADLINE_WORK_PANIC_STACKS, O_DIRECT_POOL_LARGE, copy_with_alignment, io_copy_buffer, safe_close, with_deadline};
use std::io::{self, Cursor, ErrorKind, Read, Write};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[tokio::test(start_paused = true)]
async fn the_same_copy_worker_reports_its_result_or_stops_at_the_callers_deadline() {
    enum Work {
        Finished,
        Failed,
        Panicked,
        Waiting,
    }

    async fn copy(ctx: CancellationToken, work: Work) -> anyhow::Result<usize> {
        with_deadline(ctx, Duration::from_millis(1), move |_| async move {
            match work {
                Work::Finished => Ok(4096),
                Work::Failed => Err(anyhow::anyhow!("segment unavailable")),
                Work::Panicked => panic!("copy worker panicked"),
                Work::Waiting => std::future::pending().await,
            }
        })
        .await
    }

    let ctx = CancellationToken::new();
    assert_eq!(copy(ctx.clone(), Work::Finished).await.unwrap(), 4096);
    for (work, expected) in [
        (Work::Failed, "segment unavailable"),
        (Work::Panicked, "panic in deadline-bounded work: copy worker panicked"),
        (Work::Waiting, "context deadline exceeded"),
    ] {
        assert_eq!(copy(ctx.clone(), work).await.unwrap_err().to_string(), expected);
    }
    ctx.cancel();
    assert_eq!(copy(ctx, Work::Waiting).await.unwrap_err().to_string(), "context canceled");
}

#[test]
fn chunked_copy_switches_to_buffered_io_only_for_the_last_part() {
    let mut source = vec![b'a'; 2 * DIRECTIO_ALIGN_SIZE];
    source.extend_from_slice(b"tail");
    let mut output = Vec::new();
    let mut buffer = vec![0; DIRECTIO_ALIGN_SIZE];
    let mut switches = 0;
    let mut switch = || {
        switches += 1;
        Ok(())
    };

    let copied = copy_with_alignment(&mut output, &mut Cursor::new(&source), &mut buffer, -1, &mut switch).unwrap();
    assert_eq!(copied as usize, source.len());
    assert_eq!(output, source);
    assert_eq!(switches, 1);

    let mut mixed = vec![0; source.len()];
    let mut output = Vec::new();
    let mut switched = 0;
    copy_with_alignment(&mut output, &mut Cursor::new(&source), &mut mixed, source.len() as i64, &mut || {
        switched += 1;
        Ok(())
    }).unwrap();
    assert_eq!(output, source);
    assert_eq!(switched, 1);
}

#[test]
fn chunked_copy_honors_an_empty_object_and_reports_a_premature_end() {
    let mut output = Vec::new();
    let mut buffer = vec![0; DIRECTIO_ALIGN_SIZE];
    let mut reader = Cursor::new(b"old object");
    let copied = copy_with_alignment(&mut output, &mut reader, &mut buffer, 0, &mut || panic!("empty copies do no I/O")).unwrap();
    assert_eq!(copied, 0);
    assert_eq!(reader.position(), 0);
    assert!(output.is_empty());

    let error = copy_with_alignment(&mut output, &mut reader, &mut buffer, 12, &mut || Ok(())).unwrap_err();
    assert_eq!(error.to_string(), "unexpected EOF");
    assert_eq!(output, b"old object");
}

#[test]
fn chunked_copy_reports_a_disk_error_with_or_without_a_buffered_tail() {
    struct FullDisk;
    impl Write for FullDisk {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::from(ErrorKind::StorageFull))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    for size in [DIRECTIO_ALIGN_SIZE, DIRECTIO_ALIGN_SIZE + 1, 7] {
        let data = vec![0x5a; size];
        let mut storage = vec![0; size];
        let mut switched = false;
        let error = copy_with_alignment(&mut FullDisk, &mut Cursor::new(data), &mut storage, size as i64, &mut || {
            switched = true;
            Ok(())
        })
        .unwrap_err();
        assert_eq!(error.downcast_ref::<io::Error>().unwrap().kind(), ErrorKind::StorageFull);
        assert_eq!(switched, size < DIRECTIO_ALIGN_SIZE);
    }
    let error = io_copy_buffer(&mut FullDisk, &mut b"object".as_slice(), &mut [0; 8]).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::StorageFull);
}

#[test]
fn chunked_copy_surfaces_the_source_failure_before_writing_any_bytes() {
    struct UnreadablePart;
    impl Read for UnreadablePart {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::from(ErrorKind::PermissionDenied))
        }
    }
    let mut written = Vec::new();
    let error = copy_with_alignment(&mut written, &mut UnreadablePart, &mut [0; 8], 8, &mut || panic!("no tail was read")).unwrap_err();
    assert_eq!(error.downcast_ref::<io::Error>().unwrap().kind(), ErrorKind::PermissionDenied);
    assert!(written.is_empty());
}

#[test]
fn the_large_direct_io_pool_rejects_a_recycled_block_of_the_wrong_size() {
    let original = O_DIRECT_POOL_LARGE.get_value();
    O_DIRECT_POOL_LARGE.put(Box::new(s3lite_sysio::disk::aligned_block(DIRECTIO_ALIGN_SIZE)));
    let another = O_DIRECT_POOL_LARGE.get_value();
    assert_eq!(original.len(), LARGE_BLOCK);
    assert_eq!(another.len(), LARGE_BLOCK);
    O_DIRECT_POOL_LARGE.put(original);
    O_DIRECT_POOL_LARGE.put(another);
}

#[tokio::test]
async fn closing_a_forwarding_sender_drains_queued_items_and_does_not_require_a_sender() {
    let (sender, mut reader) = tokio::sync::mpsc::channel(1);
    sender.send("last notification").await.unwrap();
    safe_close(Some(sender));
    assert_eq!(reader.recv().await, Some("last notification"));
    assert_eq!(reader.recv().await, None);
    safe_close::<&str>(None);
}

#[tokio::test(start_paused = true)]
async fn deadline_work_reports_a_failed_worker_and_contains_a_worker_panic() {
    async fn run_job(panics: bool) -> anyhow::Result<()> {
        with_deadline(CancellationToken::new(), Duration::from_secs(1), move |_| async move {
            assert!(!panics, "background copy panicked");
            Err(anyhow::anyhow!("background copy failed"))
        })
        .await
    }

    assert_eq!(run_job(false).await.unwrap_err().to_string(), "background copy failed");
    assert_eq!(run_job(true).await.unwrap_err().to_string(), "panic in deadline-bounded work: background copy panicked");
}

#[tokio::test(start_paused = true)]
async fn deadline_work_reports_panic_payloads_after_its_stack_log_budget_is_spent() {
    for index in 0..=MAX_DEADLINE_WORK_PANIC_STACKS {
        let err = with_deadline::<(), _, _>(CancellationToken::new(), Duration::from_secs(1), move |_| async move {
            std::panic::panic_any(format!("part {index} could not finish"));
        }).await.unwrap_err();
        assert_eq!(err.to_string(), format!("panic in deadline-bounded work: part {index} could not finish"));
    }
    let err = with_deadline::<(), _, _>(CancellationToken::new(), Duration::from_secs(1), |_| async {
        std::panic::panic_any(ErrorKind::StorageFull);
    }).await.unwrap_err();
    assert_eq!(err.to_string(), "panic in deadline-bounded work: unknown panic");
}
