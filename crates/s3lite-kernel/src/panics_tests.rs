use super::{TaskError, TaskPanic, guarded, join_result, panic_message, spawn_isolated, supervise};
use std::future::{Future, pending};
use std::pin::Pin;
use std::time::Duration;

#[test]
fn guarded_callbacks_can_succeed_or_report_a_panic() {
    fn call(fail: bool) -> Result<usize, TaskPanic> {
        guarded(|| {
            assert!(!fail, "callback failed");
            7
        })
    }

    assert_eq!(call(false), Ok(7));
    assert_eq!(call(true).unwrap_err().message, "callback failed");
    assert_eq!(panic_message(&"literal panic"), "literal panic");
    assert_eq!(panic_message(&String::from("owned panic")), "owned panic");
    assert_eq!(panic_message(&std::io::ErrorKind::BrokenPipe), "<non-string panic payload>");
}

#[tokio::test]
async fn a_task_panic_is_reported_separately_from_an_abort() {
    let panicked = spawn_isolated::<()>(async { panic!("background flush failed") }).await.unwrap_err();
    assert_eq!(panicked, TaskError::Panicked(TaskPanic { message: "background flush failed".into() }));
    assert_eq!(panicked.to_string(), "task panicked: background flush failed");

    let task = tokio::spawn(pending::<()>());
    task.abort();
    let cancelled = join_result(task.await).unwrap_err();
    assert_eq!(cancelled, TaskError::Cancelled);
    assert_eq!(cancelled.to_string(), "task cancelled");
}

#[tokio::test(start_paused = true)]
async fn a_supervised_task_stops_restarting_after_it_succeeds() {
    let backoff = Duration::from_secs(4);
    let start = tokio::time::Instant::now();

    let panics = supervise(make_worker(Worker::SucceedAfterOne), 3, backoff).await;
    assert_eq!(panics, [TaskPanic { message: "initial refresh failed".into() }]);
    assert!(start.elapsed() >= backoff);
    assert!(start.elapsed() < 2 * backoff);

    let panics = supervise(make_worker(Worker::SucceedAfterOne), 0, backoff).await;
    assert_eq!(panics, [TaskPanic { message: "initial refresh failed".into() }]);
}

#[test]
fn runtime_shutdown_ends_supervision_of_a_pending_task() {
    use std::task::{Context, Waker};

    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let mut supervised = Box::pin(supervise(make_worker(Worker::WaitForShutdown), 2, Duration::MAX));
    {
        let _entered = runtime.enter();
        let mut cx = Context::from_waker(Waker::noop());
        assert!(supervised.as_mut().poll(&mut cx).is_pending());
    }
    runtime.shutdown_timeout(Duration::from_secs(1));
    let mut cx = Context::from_waker(Waker::noop());
    assert_eq!(supervised.as_mut().poll(&mut cx), std::task::Poll::Ready(Vec::new()));
}

#[derive(Clone, Copy)]
enum Worker {
    SucceedAfterOne,
    WaitForShutdown,
}

fn make_worker(worker: Worker) -> impl FnMut(u32) -> Pin<Box<dyn Future<Output = ()> + Send>> {
    move |attempt| Box::pin(async move {
        match worker {
            Worker::SucceedAfterOne => assert!(attempt > 0, "initial refresh failed"),
            Worker::WaitForShutdown => pending::<()>().await,
        }
    })
}
