//! vendor shim `testing` (owner: G1) -- Go's `testing.TB` interface (only the logger test target uses it).
//! Methods take `&self`; `Arc<dyn TB>` is what `testlogger` stores.  `StdTB` is a stderr/stdout backed
//! implementation (panics on `Fatal*` / `FailNow`) so non-`cargo test` code can supply a TB.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};

/// testing.TB
pub trait TB: Send + Sync {
    fn Name(&self) -> String;
    fn Helper(&self) {}
    fn Log(&self, args: &str) {
        self.Logf(args)
    }
    fn Logf(&self, msg: &str);
    fn Error(&self, args: &str) {
        self.Errorf(args)
    }
    fn Errorf(&self, msg: &str);
    fn Fatal(&self, args: &str) {
        self.Fatalf(args)
    }
    fn Fatalf(&self, msg: &str);
    fn Fail(&self);
    fn FailNow(&self);
    fn Failed(&self) -> bool;
    fn Skip(&self, args: &str) {
        self.Logf(args);
        self.SkipNow()
    }
    fn Skipf(&self, msg: &str) {
        self.Logf(msg);
        self.SkipNow()
    }
    fn SkipNow(&self) {}
    fn Skipped(&self) -> bool {
        false
    }
    fn Cleanup(&self, f: Box<dyn FnOnce() + Send>);
    fn TempDir(&self) -> String;
    fn Setenv(&self, key: &str, value: &str) {
        std::env::set_var(key, value);
    }
}

/// A TB writing to stdout/stderr; `Fatal*` panics (the closest thing to `runtime.Goexit`).
pub struct StdTB {
    pub name: String,
    failed: AtomicBool,
    cleanups: parking_lot::Mutex<Vec<Box<dyn FnOnce() + Send>>>,
}

impl StdTB {
    pub fn new(name: &str) -> StdTB {
        StdTB { name: name.to_string(), failed: AtomicBool::new(false), cleanups: parking_lot::Mutex::new(Vec::new()) }
    }

    /// Runs the registered Cleanup functions in LIFO order.
    pub fn RunCleanups(&self) {
        let mut v = std::mem::take(&mut *self.cleanups.lock());
        while let Some(f) = v.pop() {
            f();
        }
    }
}

impl TB for StdTB {
    fn Name(&self) -> String {
        self.name.clone()
    }
    fn Logf(&self, msg: &str) {
        println!("{}", msg);
    }
    fn Errorf(&self, msg: &str) {
        eprintln!("{}", msg);
        self.failed.store(true, Ordering::SeqCst);
    }
    fn Fatalf(&self, msg: &str) {
        eprintln!("{}", msg);
        self.failed.store(true, Ordering::SeqCst);
        panic!("{}", msg);
    }
    fn Fail(&self) {
        self.failed.store(true, Ordering::SeqCst);
    }
    fn FailNow(&self) {
        self.failed.store(true, Ordering::SeqCst);
        panic!("FailNow");
    }
    fn Failed(&self) -> bool {
        self.failed.load(Ordering::SeqCst)
    }
    fn Cleanup(&self, f: Box<dyn FnOnce() + Send>) {
        self.cleanups.lock().push(f);
    }
    fn TempDir(&self) -> String {
        let d = std::env::temp_dir().join(format!("{}-{}", self.name.replace('/', "_"), std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        d.to_string_lossy().to_string()
    }
}
