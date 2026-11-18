//! The supervisor: restarts, back-off, cancellation and the report. Time is virtual (`start_paused`), the log goes to a
//! capturing sink, so nothing sleeps for real and nothing depends on scheduling.
use super::*;
use futures::future::BoxFuture;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

const FAST: Backoff = Backoff { initial: Duration::from_millis(5), max: Duration::from_millis(20), healthy_after: Duration::from_secs(1) };

static CAPTURED: Mutex<Vec<String>> = Mutex::new(Vec::new());
static TEST_LOG: LogSink = LogSink(OnceLock::new());
static SUPERVISOR: Supervisor = Supervisor { backoff: FAST, log: &TEST_LOG };

fn capture(message: &str) {
    CAPTURED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(message.to_string());
}

fn captured() -> Vec<String> {
    CAPTURED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

/// Every report of the loop `name`.
fn reports_of(name: &str) -> Vec<String> {
    let marker = format!("background loop `{name}` panicked");
    captured().into_iter().filter(|message| message.contains(&marker)).collect()
}

fn install_capture() {
    TEST_LOG.install(capture);
}

/// What the supervised loop does on its n-th run (counted from 0).
type Behaviour = Arc<dyn Fn(u32) -> BoxFuture<'static, ()> + Send + Sync>;

/// The one `spawn` instantiation: every run calls `behaviour` with the run number, a panic of the call itself included.
fn launch(supervisor: &'static Supervisor, name: &'static str, token: CancellationToken, behaviour: Behaviour) -> (JoinHandle<()>, Arc<AtomicU32>) {
    let runs = Arc::new(AtomicU32::new(0));
    let counter = runs.clone();
    let handle = supervisor.spawn(name, token, move || behaviour(counter.fetch_add(1, Ordering::SeqCst)));
    (handle, runs)
}

fn returns() -> Behaviour {
    Arc::new(|_run| -> BoxFuture<'static, ()> { Box::pin(async {}) })
}

fn panics_until(first_good_run: u32, payload: &'static str) -> Behaviour {
    Arc::new(move |run| -> BoxFuture<'static, ()> {
        if run < first_good_run {
            panic!("{payload} {run}");
        }
        Box::pin(async {})
    })
}

#[tokio::test(start_paused = true)]
async fn a_loop_that_returns_is_not_restarted_and_nothing_is_reported() {
    install_capture();
    let (handle, runs) = launch(&SUPERVISOR, "returns", CancellationToken::new(), returns());
    handle.await.expect("supervisor task");
    assert_eq!(runs.load(Ordering::SeqCst), 1);
    assert!(reports_of("returns").is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_panicking_loop_is_restarted_with_a_doubling_capped_delay_until_it_returns() {
    install_capture();
    let started = Instant::now();
    let (handle, runs) = launch(&SUPERVISOR, "doubling", CancellationToken::new(), panics_until(5, "boom"));
    handle.await.expect("supervisor task");
    assert_eq!(runs.load(Ordering::SeqCst), 6);
    let reports = reports_of("doubling");
    assert_eq!(reports.len(), 5);
    for (report, (restart, delay)) in reports.iter().zip([(1, "5ms"), (2, "10ms"), (3, "20ms"), (4, "20ms"), (5, "20ms")]) {
        assert!(report.contains(&format!("(restart #{restart} in {delay})")), "{report}");
    }
    assert!(reports[0].contains("panicked: boom 0 "), "a formatted payload is a String: {}", reports[0]);
    assert_eq!(started.elapsed(), Duration::from_millis(5 + 10 + 20 + 20 + 20));
}

#[tokio::test(start_paused = true)]
async fn a_cancelled_token_stops_the_restarts() {
    install_capture();
    let token = CancellationToken::new();
    let (handle, runs) = launch(&SUPERVISOR, "cancelled", token.clone(), panics_until(u32::MAX, "always"));
    // runs at 0 ms and 5 ms; the next one would be at 15 ms
    tokio::time::sleep(Duration::from_millis(12)).await;
    token.cancel();
    handle.await.expect("supervisor task");
    let seen = runs.load(Ordering::SeqCst);
    assert_eq!(seen, 2);
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(runs.load(Ordering::SeqCst), seen, "no restart after the cancel");
}

#[tokio::test(start_paused = true)]
async fn a_run_that_was_healthy_for_long_starts_the_delays_again() {
    install_capture();
    let behaviour: Behaviour = Arc::new(|run| -> BoxFuture<'static, ()> {
        match run {
            0 | 1 => panic!("early {run}"),
            2 => Box::pin(async {
                tokio::time::sleep(Duration::from_secs(2)).await;
                panic!("late");
            }),
            3 => panic!("early again"),
            _ => Box::pin(async {}),
        }
    });
    let (handle, _runs) = launch(&SUPERVISOR, "healthy", CancellationToken::new(), behaviour);
    handle.await.expect("supervisor task");
    let delays: Vec<String> = reports_of("healthy")
        .iter()
        .map(|report| report.split(" in ").nth(1).expect("delay part").split(')').next().expect("closing parenthesis").to_string())
        .collect();
    // 5ms, 10ms, then the long run ends and the delay starts over at 5ms, then 10ms again
    assert_eq!(delays, ["5ms", "10ms", "5ms", "10ms"]);
}

#[tokio::test(start_paused = true)]
async fn payloads_are_reported_as_text_or_named() {
    install_capture();
    let behaviour: Behaviour = Arc::new(|run| -> BoxFuture<'static, ()> {
        match run {
            0 => panic!("a literal"),
            1 => std::panic::panic_any(7u8),
            _ => Box::pin(async {}),
        }
    });
    let (handle, _runs) = launch(&SUPERVISOR, "payloads", CancellationToken::new(), behaviour);
    handle.await.expect("supervisor task");
    let reports = reports_of("payloads");
    assert!(reports[0].contains("panicked: a literal ("), "{}", reports[0]);
    assert!(reports[1].contains("panicked: non-string panic payload ("), "{}", reports[1]);
}

#[tokio::test(start_paused = true)]
async fn the_backtrace_noted_by_the_panic_hook_is_used_once_and_then_captured_afresh() {
    install_capture();
    let behaviour: Behaviour = Arc::new(|run| -> BoxFuture<'static, ()> {
        if run == 0 {
            note_panic_backtrace("noted by the hook".to_string());
        }
        if run < 2 {
            panic!("with backtrace");
        }
        Box::pin(async {})
    });
    let (handle, _runs) = launch(&SUPERVISOR, "backtrace", CancellationToken::new(), behaviour);
    handle.await.expect("supervisor task");
    let reports = reports_of("backtrace");
    assert!(reports[0].contains("stack:\nnoted by the hook"), "{}", reports[0]);
    assert!(!reports[1].contains("noted by the hook"), "{}", reports[1]);
    assert!(reports[1].contains("stack:\n") && reports[1].len() > reports[0].len(), "a forced capture follows");
}

#[test]
fn an_empty_log_sink_writes_to_stderr_and_the_first_installed_sink_wins() {
    static FRESH: LogSink = LogSink(OnceLock::new());
    FRESH.write("an empty sink goes to stderr");
    FRESH.install(capture);
    FRESH.install(|_message| panic!("the first sink stays"));
    FRESH.write("through the installed sink");
    assert!(captured().iter().any(|line| line == "through the installed sink"));
}

#[tokio::test(start_paused = true)]
async fn the_server_supervisor_reports_through_the_installed_server_sink() {
    set_log_sink(capture);
    let runs = Arc::new(AtomicU32::new(0));
    let counter = runs.clone();
    let handle = spawn_supervised("server-loop", CancellationToken::new(), move || {
        if counter.fetch_add(1, Ordering::SeqCst) == 0 {
            panic!("server loop dies once");
        }
        std::future::ready(())
    });
    handle.await.expect("supervisor task");
    assert_eq!(runs.load(Ordering::SeqCst), 2);
    let reports = reports_of("server-loop");
    assert_eq!(reports.len(), 1);
    assert!(reports[0].contains("(restart #1 in 1s)"), "{}", reports[0]);
}
