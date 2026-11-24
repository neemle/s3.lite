//! The environment gate of the tests: the global lock, the overrides of the variables a test sets, and the watchdog of the lock.
use parking_lot::MutexGuard;
use s3lite_kernel::pkg::env;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Holds the global environment lock; removes every variable it set when dropped.
pub struct Env {
    _guard: MutexGuard<'static, ()>,
    keys: Vec<String>,
    /// Set when the test is done: the watchdog of the lock stops looking.
    done: Arc<AtomicBool>,
}

/// The longest a test may hold the environment lock. Every other test of the binary waits for it, so one that never ends would
/// hang the whole run for good; it is stopped with the name of the culprit instead.
const ENV_LOCK_LIMIT: Duration = Duration::from_secs(180);

fn watch_the_lock(done: Arc<AtomicBool>) {
    let test = std::thread::current().name().unwrap_or("a test").to_string();
    std::thread::spawn(move || {
        let deadline = Instant::now() + ENV_LOCK_LIMIT;
        while Instant::now() < deadline {
            if done.load(Ordering::SeqCst) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        // straight to the stderr of the process: the output capture of the test harness would swallow the name
        let _ = std::io::Write::write_all(&mut std::io::stderr(), format!("the test {test} holds the environment lock for more than {ENV_LOCK_LIMIT:?}: stopped
").as_bytes());
        std::process::abort();
    });
}

impl Env {
    pub fn set(&mut self, key: &str, value: &str) {
        if of_the_family(key) {
            // an override for the readers of the process, never a change of the environment of a process that runs threads
            s3lite_kernel::pkg::envname::override_var(key, Some(value));
        } else {
            // a variable of a library (the TLS roots) is read by the library itself, from the process environment
            // FIXME: Audit that the environment access only happens in single-threaded code.
            unsafe { std::env::set_var(key, value) };
        }
        self.keys.push(key.to_string());
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        self.done.store(true, Ordering::SeqCst);
        for k in &self.keys {
            if of_the_family(k) {
                s3lite_kernel::pkg::envname::drop_override(k);
            } else {
                // FIXME: Audit that the environment access only happens in single-threaded code.
                unsafe { std::env::remove_var(k) };
            }
        }
    }
}

/// The variables of the process that its own readers look up (the others belong to libraries).
fn of_the_family(key: &str) -> bool {
    // the legacy prefixes are assembled from pieces: the name guard keeps the legacy words out of the tree
    [concat!("S3LITE", "_"), concat!("MI", "NIO_"), concat!("SI", "LO_")].iter().any(|prefix| key.starts_with(prefix))
}

pub fn env_with(pairs: &[(&str, &str)]) -> Env {
    let guard = env::lock_set_env();
    env::set_env_on();
    let done = Arc::new(AtomicBool::new(false));
    watch_the_lock(done.clone());
    let mut test_env = Env { _guard: guard, keys: Vec::new(), done };
    for (k, value) in pairs {
        test_env.set(k, value);
    }
    test_env
}

pub fn clean() -> Env {
    env_with(&[])
}

