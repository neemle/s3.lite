//! Supervisor for the long-lived background loops of the server (DOS-83 leftover, round 4).
//!
//! The reference crashes the whole process when a task panics; this port isolates panics per task, which left a
//! loop that panicked dead (only a log line) while the server kept answering requests half-working. A supervised
//! loop is restarted after a panic: the panic is logged with its message and backtrace, the restart waits with a
//! capped exponential back-off (reset after a run that lasted `healthy_after`), and a loop that returns normally or
//! whose token is cancelled is not restarted.
//!
//! The loop is given as a factory `Fn() -> Future` because a future cannot be run again after it panicked: every
//! restart builds a fresh one from the same captured handles (so the captures must be cheap clones: `Arc`s, tokens,
//! channel receivers behind an `Arc<Mutex<..>>`, ...).
use std::cell::RefCell;
use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::sync::OnceLock;
use std::time::Duration;

use futures::FutureExt;
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

/// Restart delays: the first restart waits `initial`, every further one doubles up to `max`; a run that lasted
/// `healthy_after` before panicking starts again from `initial`.
#[derive(Clone, Copy, Debug)]
struct Backoff {
    initial: Duration,
    max: Duration,
    healthy_after: Duration,
}

/// Where the supervisor's report goes: the sink the bootstrap installed, stderr until then.
struct LogSink(OnceLock<fn(&str)>);

impl LogSink {
    fn install(&self, sink: fn(&str)) {
        let _ = self.0.set(sink);
    }

    fn write(&self, message: &str) {
        match self.0.get() {
            Some(sink) => sink(message),
            None => eprintln!("{message}"),
        }
    }
}

static SERVER_LOG: LogSink = LogSink(OnceLock::new());

/// Sends the supervisor's report to the server log (bootstrap installs the console logger; stderr until then).
pub fn set_log_sink(sink: fn(&str)) {
    SERVER_LOG.install(sink);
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

/// Restarts a background loop after every panic, waiting `backoff` (doubling) in between, and reports to `log`.
struct Supervisor {
    backoff: Backoff,
    log: &'static LogSink,
}

static SERVER_SUPERVISOR: Supervisor = Supervisor {
    backoff: Backoff { initial: Duration::from_secs(1), max: Duration::from_secs(60), healthy_after: Duration::from_secs(300) },
    log: &SERVER_LOG,
};

/// Spawns `make()` as a supervised task with the default back-off.
pub fn spawn_supervised<F, Fut>(name: &'static str, token: CancellationToken, make: F) -> JoinHandle<()>
where
    F: Fn() -> Fut + Send + Sync + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    SERVER_SUPERVISOR.spawn(name, token, make)
}

impl Supervisor {
    fn spawn<F, Fut>(&'static self, name: &'static str, token: CancellationToken, make: F) -> JoinHandle<()>
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        tokio::spawn(self.supervise(name, token, make))
    }

    async fn supervise<F, Fut>(&self, name: &'static str, token: CancellationToken, make: F)
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let mut delay = self.backoff.initial;
        let mut restarts = 0u64;
        loop {
            let started = Instant::now();
            let run = AssertUnwindSafe(async { make().await }).catch_unwind().await;
            let Err(payload) = run else { return };
            if started.elapsed() >= self.backoff.healthy_after {
                delay = self.backoff.initial;
            }
            restarts += 1;
            self.report(name, payload.as_ref(), delay, restarts);
            if !wait_or_cancel(&token, delay).await {
                return;
            }
            delay = (delay * 2).min(self.backoff.max);
        }
    }

    fn report(&self, name: &str, payload: &(dyn std::any::Any + Send), restart_in: Duration, restarts: u64) {
        let backtrace = take_backtrace();
        self.log.write(&format!(
            "background loop `{name}` panicked: {} (restart #{restarts} in {restart_in:?})
stack:
{backtrace}",
            panic_text(payload)
        ));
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
mod tests;
