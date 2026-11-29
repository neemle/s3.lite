//! Helpers of the unit tests of the composition root. The environment variables and the exit function of the logger are
//! shared by every test of the process: a test that reads or sets them takes the lock of [`Environment`].
use crate::cmd::App;
use s3lite_api::cmd::AppState;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

pub(crate) mod boot_objects;

static ENVIRONMENT_LOCK: Mutex<()> = Mutex::new(());

/// Exclusive use of the process environment for one test; the variables it changed are restored when it ends.
pub(crate) struct Environment {
    _lock: MutexGuard<'static, ()>,
    saved: Vec<(String, Option<String>)>,
}

impl Environment {
    pub(crate) fn lock() -> Environment {
        Environment { _lock: ENVIRONMENT_LOCK.lock().unwrap_or_else(PoisonError::into_inner), saved: Vec::new() }
    }

    fn remember(&mut self, name: &str) {
        if !self.saved.iter().any(|(saved_name, _)| saved_name == name) {
            self.saved.push((name.to_string(), std::env::var(name).ok()));
        }
    }

    pub(crate) fn set(&mut self, name: &str, value: &str) {
        self.remember(name);
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::set_var(name, value) };
    }

    pub(crate) fn remove(&mut self, name: &str) {
        self.remember(name);
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::remove_var(name) };
    }
}

impl Drop for Environment {
    fn drop(&mut self) {
        for (name, value) in self.saved.drain(..) {
            match value {
                // FIXME: Audit that the environment access only happens in single-threaded code.
                Some(value) => unsafe { std::env::set_var(name, value) },
                // FIXME: Audit that the environment access only happens in single-threaded code.
                None => unsafe { std::env::remove_var(name) },
            }
        }
    }
}

/// A process state of its own (leaked, as the process entry does).
pub(crate) fn fresh_app() -> App {
    Box::leak(Box::new(AppState::new()))
}

/// A directory that exists for the life of the value.
pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new(tag: &str) -> TempDir {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.subsec_nanos());
        let path = std::env::temp_dir().join(format!("s3lite-app-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&path).expect("a temporary directory");
        TempDir(path)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    /// The path of `name` inside the directory, as text.
    pub(crate) fn join(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().to_string()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Replaces the exit function of the logger with one that records the codes; the default one is back when the value drops.
pub(crate) struct RecordedExits {
    codes: std::sync::Arc<Mutex<Vec<i32>>>,
}

impl RecordedExits {
    /// The exit function is shared by the process like the environment: the lock of the test is the proof of exclusive use.
    pub(crate) fn install(_environment: &Environment) -> RecordedExits {
        let codes = std::sync::Arc::new(Mutex::new(Vec::new()));
        let recorder = codes.clone();
        *s3lite_api::internal::logger::EXIT_FUNC.write() = std::sync::Arc::new(move |code| recorder.lock().unwrap_or_else(PoisonError::into_inner).push(code));
        RecordedExits { codes }
    }

    pub(crate) fn codes(&self) -> Vec<i32> {
        self.codes.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Drop for RecordedExits {
    fn drop(&mut self) {
        *s3lite_api::internal::logger::EXIT_FUNC.write() = std::sync::Arc::new(|code| std::process::exit(code));
    }
}
