use s3lite_kernel::panics::*;
use s3lite_testkit::panic_message as testkit_message;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[test]
fn panic_message_reads_str_string_and_other_payloads() {
    assert_eq!(panic_message(&"static text"), "static text");
    assert_eq!(panic_message(&String::from("owned text")), "owned text");
    assert_eq!(panic_message(&42u32), "<non-string panic payload>");
    // agrees with the dev helper on the textual payloads
    assert_eq!(testkit_message(&"x"), panic_message(&"x"));
}

#[test]
fn guarded_returns_the_value_or_the_panic() {
    assert_eq!(guarded(|| 5), Ok(5));
    let n = 3;
    let e = guarded(|| -> u8 { panic!("boom {n}") }).unwrap_err();
    assert_eq!(e, TaskPanic { message: "boom 3".into() });
    let e = guarded(|| -> u8 { std::panic::panic_any(1.5f64) }).unwrap_err();
    assert_eq!(e.message, "<non-string panic payload>");
}

#[test]
fn a_panic_in_one_callback_does_not_stop_the_others() {
    let calls = AtomicUsize::new(0);
    let callbacks: Vec<Box<dyn Fn() + Send + Sync + '_>> = vec![
        Box::new(|| panic!("first fails")),
        Box::new(|| {
            calls.fetch_add(1, Ordering::SeqCst);
        }),
    ];
    for _round in 0..2 {
        let results: Vec<_> = callbacks.iter().map(guarded).collect();
        assert_eq!(results[0].as_ref().unwrap_err().message, "first fails");
        assert!(results[1].is_ok());
    }
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn join_result_maps_panics_and_cancellation() {
    assert_eq!(join_result(tokio::spawn(async { 7 }).await), Ok(7));
    let r = join_result(tokio::spawn(async { panic!("task blew up") }).await);
    assert_eq!(r, Err::<(), _>(TaskError::Panicked(TaskPanic { message: "task blew up".into() })));
    let h = tokio::spawn(async {
        tokio::time::sleep(Duration::from_secs(60)).await;
    });
    h.abort();
    assert_eq!(join_result(h.await), Err(TaskError::Cancelled));
}

#[tokio::test]
async fn spawn_isolated_reports_the_panic_and_sibling_tasks_still_finish() {
    let sibling = tokio::spawn(async { "sibling done" });
    let r = spawn_isolated(async { panic!("worker exploded") }).await;
    assert_eq!(r, Err::<(), _>(TaskError::Panicked(TaskPanic { message: "worker exploded".into() })));
    assert_eq!(sibling.await.unwrap(), "sibling done");
    assert_eq!(spawn_isolated(async { 1 + 1 }).await, Ok(2));
    let r = spawn_isolated(async { std::panic::panic_any(9u8) }).await;
    assert!(matches!(r, Err::<(), _>(TaskError::Panicked(p)) if p.message == "<non-string panic payload>"));
}

#[test]
fn task_error_display_and_error_trait() {
    let p = TaskError::Panicked(TaskPanic { message: "x".into() });
    assert_eq!(p.to_string(), "task panicked: x");
    assert_eq!(TaskError::Cancelled.to_string(), "task cancelled");
    let boxed: Box<dyn std::error::Error> = Box::new(p);
    assert_eq!(boxed.to_string(), "task panicked: x");
}

// `supervise` is always called with the same boxed closure type, so a single instantiation covers all of its branches.
type Make = Box<dyn FnMut(u32) -> futures::future::BoxFuture<'static, ()> + Send>;

fn make(f: impl Fn(u32) -> futures::future::BoxFuture<'static, ()> + Send + 'static) -> Make {
    Box::new(f)
}

async fn fail_until(attempt: u32, succeed_at: u32) {
    if attempt < succeed_at {
        panic!("attempt {attempt} failed");
    }
}

#[tokio::test(start_paused = true)]
async fn supervise_restarts_with_backoff_until_the_task_succeeds() {
    let t0 = tokio::time::Instant::now();
    let seen = supervise(
        make(|attempt| Box::pin(fail_until(attempt, 2))),
        5,
        Duration::from_secs(10),
    )
    .await;
    assert_eq!(seen.iter().map(|p| p.message.as_str()).collect::<Vec<_>>(), vec!["attempt 0 failed", "attempt 1 failed"]);
    assert_eq!(t0.elapsed(), Duration::from_secs(20), "one back-off per panic, none after the success");
}

#[tokio::test(start_paused = true)]
async fn supervise_gives_up_after_max_restarts() {
    let t0 = tokio::time::Instant::now();
    let seen = supervise(make(|_| Box::pin(async { panic!("always") })), 2, Duration::from_secs(1)).await;
    assert_eq!(seen.len(), 3, "the first run plus two restarts");
    assert_eq!(t0.elapsed(), Duration::from_secs(3));
    // no restarts allowed
    let seen = supervise(make(|_| Box::pin(async { panic!("once") })), 0, Duration::from_secs(1)).await;
    assert_eq!(seen.len(), 1);
}

#[test]
fn supervise_stops_when_the_task_is_cancelled_by_a_runtime_shutdown() {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
    let handle = rt.handle().clone();
    let _enter = handle.enter();
    let starts = Arc::new(AtomicUsize::new(0));
    let s = starts.clone();
    let supervised = supervise(
        make(move |_| {
            let s = s.clone();
            Box::pin(async move {
                s.fetch_add(1, Ordering::SeqCst);
                std::future::pending::<()>().await;
            })
        }),
        3,
        Duration::from_millis(1),
    );
    // drive the supervisor on this thread (outside tokio) and tear the runtime down from another thread:
    // the supervised task is dropped, which is a cancellation and not a panic, and is not restarted
    let killer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        rt.shutdown_background();
    });
    let seen = futures::executor::block_on(supervised);
    killer.join().unwrap();
    assert!(seen.is_empty());
    assert_eq!(starts.load(Ordering::SeqCst), 1);
}
