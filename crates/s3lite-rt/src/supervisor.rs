//! Supervisor for the long-lived background loops of the server (DOS-83 leftover, round 4).
//!
//! Go crashes the whole process when a goroutine panics; this port isolates panics per task, which left a loop
//! that panicked dead (only a log line) while the server kept answering requests half-working. A supervised loop is
//! restarted after a panic: the panic is logged with its message and backtrace, the restart waits with a capped
//! exponential back-off (reset after a run that lasted `healthy_after`), and a loop that returns normally or whose
//! token is cancelled is not restarted.
//!
//! The loop is given as a factory `Fn() -> Future` because a future cannot be run again after it panicked: every
//! restart builds a fresh one from the same captured handles (so the captures must be cheap clones: `Arc`s, tokens,
//! channel receivers behind an `Arc<Mutex<..>>`, ...).
use std::cell::RefCell;
use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use futures::FutureExt;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

/// Restart delays: the first restart waits `initial`, every further one doubles up to `max`; a run that lasted
/// `healthy_after` before panicking starts again from `initial`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Backoff {
    pub initial: Duration,
    pub max: Duration,
    pub healthy_after: Duration,
}

pub(crate) const DEFAULT_BACKOFF: Backoff =
    Backoff { initial: Duration::from_secs(1), max: Duration::from_secs(60), healthy_after: Duration::from_secs(300) };

static SINK: OnceLock<fn(&str)> = OnceLock::new();

/// Sends the supervisor's report to the server log (bootstrap installs the console logger; stderr until then).
pub fn set_log_sink(f: fn(&str)) {
    let _ = SINK.set(f);
}

fn log(message: &str) {
    match SINK.get() {
        Some(f) => f(message),
        None => eprintln!("{message}"),
    }
}

thread_local! {
    static LAST_BACKTRACE: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Called by the panic hook on the panicking thread: keeps the backtrace for the supervisor that catches the unwind
/// on the same thread a moment later.
pub fn note_panic_backtrace(backtrace: String) {
    LAST_BACKTRACE.with(|slot| *slot.borrow_mut() = Some(backtrace));
}

fn take_backtrace() -> String {
    LAST_BACKTRACE
        .with(|slot| slot.borrow_mut().take())
        .unwrap_or_else(|| std::backtrace::Backtrace::force_capture().to_string())
}

fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        return (*message).to_string();
    }
    payload
        .downcast_ref::<String>()
        .cloned()
        .unwrap_or_else(|| "non-string panic payload".to_string())
}

fn report(name: &str, payload: &(dyn std::any::Any + Send), restart_in: Duration, restarts: u64) {
    let bt = take_backtrace();
    log(&format!(
        "background loop `{name}` panicked: {} (restart #{restarts} in {restart_in:?})\nstack:\n{bt}",
        panic_text(payload)
    ));
}

/// Spawns `make()` as a supervised task with the default back-off.
pub fn spawn_supervised<F, Fut>(name: &'static str, token: CancellationToken, make: F) -> JoinHandle<()>
where
    F: Fn() -> Fut + Send + Sync + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    spawn_supervised_with(DEFAULT_BACKOFF, name, token, make)
}

/// Same with an explicit back-off (tests use millisecond delays).
pub(crate) fn spawn_supervised_with<F, Fut>(
    policy: Backoff,
    name: &'static str,
    token: CancellationToken,
    make: F,
) -> JoinHandle<()>
where
    F: Fn() -> Fut + Send + Sync + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    tokio::spawn(supervise(policy, name, token, make))
}

async fn supervise<F, Fut>(policy: Backoff, name: &'static str, token: CancellationToken, make: F)
where
    F: Fn() -> Fut + Send + Sync + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let mut delay = policy.initial;
    let mut restarts = 0u64;
    loop {
        let started = Instant::now();
        let run = AssertUnwindSafe(async { make().await }).catch_unwind().await;
        let Err(payload) = run else { return };
        if started.elapsed() >= policy.healthy_after {
            delay = policy.initial;
        }
        restarts += 1;
        report(name, payload.as_ref(), delay, restarts);
        if !wait_or_cancel(&token, delay).await {
            return;
        }
        delay = (delay * 2).min(policy.max);
    }
}

/// Sleeps `delay`; false when the token was cancelled before or during the wait.
async fn wait_or_cancel(token: &CancellationToken, delay: Duration) -> bool {
    tokio::select! {
        _ = token.cancelled() => false,
        _ = tokio::time::sleep(delay) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;

    const FAST: Backoff = Backoff {
        initial: Duration::from_millis(5),
        max: Duration::from_millis(20),
        healthy_after: Duration::from_secs(60),
    };

    /// Polls `cond` for up to 10 s: capturing the backtrace of a panic can take a while in a debug build.
    async fn wait_until(cond: impl Fn() -> bool) {
        for _ in 0..1000 {
            if cond() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("condition not reached in 10 s");
    }

    /// A loop that panics on its first run, then works until the shutdown token is cancelled.
    async fn dies_first_then_ticks(runs: Arc<AtomicU32>, ticks: Arc<AtomicU32>, token: CancellationToken) {
        if runs.fetch_add(1, Ordering::SeqCst) == 0 {
            panic!("first run dies");
        }
        // A well-behaved loop: works until the shutdown token is cancelled.
        while !token.is_cancelled() {
            ticks.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }

    async fn dies_three_times(runs: Arc<AtomicU32>) {
        if runs.fetch_add(1, Ordering::SeqCst) < 3 {
            panic!("boom {}", runs.load(Ordering::SeqCst));
        }
    }

    async fn always_dies(runs: Arc<AtomicU32>) {
        runs.fetch_add(1, Ordering::SeqCst);
        panic!("always");
    }

    /// A factory that panics (before producing a future) on its first five calls.
    fn factory_dies_five_times(times: &parking_lot::Mutex<Vec<Instant>>) -> std::future::Ready<()> {
        let mut guard = times.lock();
        guard.push(Instant::now());
        if guard.len() < 6 {
            panic!("factory");
        }
        std::future::ready(())
    }

    #[tokio::test]
    async fn loop_survives_a_panic_keeps_working_and_stops_on_shutdown() {
        let runs = Arc::new(AtomicU32::new(0));
        let ticks = Arc::new(AtomicU32::new(0));
        let token = CancellationToken::new();
        let (task_runs, task_ticks, tk) = (runs.clone(), ticks.clone(), token.clone());
        let handle = spawn_supervised_with(FAST, "test-survive", token.clone(), move || {
            dies_first_then_ticks(task_runs.clone(), task_ticks.clone(), tk.clone())
        });
        wait_until(|| ticks.load(Ordering::SeqCst) > 3).await;
        assert_eq!(runs.load(Ordering::SeqCst), 2, "restarted exactly once");
        token.cancel();
        tokio::time::timeout(Duration::from_secs(5), handle).await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn panicking_loop_is_restarted_until_it_returns() {
        let runs = Arc::new(AtomicU32::new(0));
        let task_runs = runs.clone();
        let handle = spawn_supervised_with(FAST, "test-loop", CancellationToken::new(), move || dies_three_times(task_runs.clone()));
        tokio::time::timeout(Duration::from_secs(5), handle).await.unwrap().unwrap();
        assert_eq!(runs.load(Ordering::SeqCst), 4);
    }

    #[tokio::test]
    async fn cancelled_token_stops_restarts() {
        let runs = Arc::new(AtomicU32::new(0));
        let task_runs = runs.clone();
        let token = CancellationToken::new();
        let handle = spawn_supervised_with(FAST, "test-cancel", token.clone(), move || always_dies(task_runs.clone()));
        wait_until(|| runs.load(Ordering::SeqCst) >= 2).await;
        token.cancel();
        tokio::time::timeout(Duration::from_secs(10), handle).await.unwrap().unwrap();
        let seen = runs.load(Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(runs.load(Ordering::SeqCst), seen, "no restart after cancel");
    }

    #[tokio::test]
    async fn factory_panic_is_supervised_and_backoff_is_capped() {
        let times = Arc::new(parking_lot::Mutex::new(Vec::<Instant>::new()));
        let task_times = times.clone();
        let token = CancellationToken::new();
        let handle = spawn_supervised_with(FAST, "test-factory", token.clone(), move || factory_dies_five_times(&task_times));
        tokio::time::timeout(Duration::from_secs(5), handle).await.unwrap().unwrap();
        let guard = times.lock();
        assert_eq!(guard.len(), 6);
        let last = guard[5] - guard[4];
        assert!(last < Duration::from_millis(200), "delay is capped near 20ms, was {last:?}");
    }
}
