use crate::cmd::*;
use crate::prelude::*;
use crate::admin_types;
use crate::s3_client::pkg::tags;
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::StorageAPI;
use crate::cmd::tests::server::Reply;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use crate::cmd::tests::faulty_objects::faulty_objects::FaultyObjects;

impl FaultyObjects {
/// Puts a faulty layer over the object layer of the server; the handlers see it from the next call on.
    pub fn install(app: &'static AppState) -> Arc<FaultyObjects> {
        let inner = app.infra.object_layer().expect("object layer");
        let faulty = Arc::new(FaultyObjects { inner, failing: parking_lot::Mutex::new(HashMap::new()), calls: AtomicUsize::new(0), nth: AtomicUsize::new(usize::MAX), pretend_buckets: std::sync::atomic::AtomicBool::new(false), failing_locks: std::sync::atomic::AtomicBool::new(false) });
        *app.infra.objects.write() = Some(faulty.clone());
        faulty
    }

/// Every call of the method fails from now on.
    pub fn fail(&self, method: &'static str) {
        self.fail_after(method, 0);
    }

/// The method passes the given number of calls, then fails.
    pub(crate) fn fail_after(&self, method: &'static str, passes: usize) {
        self.failing.lock().insert(method, passes);
    }

/// From now on the layer answers a request for a bucket with success and makes none.
    pub(crate) fn pretend_buckets_are_made(&self) {
        self.pretend_buckets.store(true, Ordering::SeqCst);
    }

/// From now on the locks of the namespace are refused (the other calls are not counted for it).
    pub(crate) fn refuse_locks(&self) {
        self.failing_locks.store(true, Ordering::SeqCst);
    }

/// The method works again.
    pub fn heal(&self, method: &'static str) {
        self.failing.lock().remove(method);
    }

/// The call of the given number (counted from now on, all methods together) fails, the others pass.
    pub(crate) fn fail_nth(&self, nth: usize) {
        self.calls.store(0, Ordering::SeqCst);
        self.nth.store(nth, Ordering::SeqCst);
    }

/// Runs the call once for each storage call it makes, with that storage call failing, and gives the status of each
    /// reply: every error branch behind a storage call of the handler is taken once.
    pub async fn sweep<F, Fut>(&self, call: F) -> Vec<u16>
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Reply>,
    {
        self.sweep_after(|| async {}, call).await
    }

/// The same, with something to set up before each run of the call (its storage calls do not fail).
    pub(crate) async fn sweep_after<S, SetUp, F, Fut>(&self, mut set_up: S, mut call: F) -> Vec<u16>
    where
        S: FnMut() -> SetUp,
        SetUp: std::future::Future<Output = ()>,
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Reply>,
    {
        let mut statuses = Vec::new();
        for nth in 0.. {
            self.fail_nth(usize::MAX);
            set_up().await;
            self.fail_nth(nth);
            let reply = call().await;
            if self.calls.load(Ordering::SeqCst) <= nth {
                break;
            }
            statuses.push(reply.status);
        }
        self.fail_nth(usize::MAX);
        statuses
    }

pub(super) fn injected(&self, method: &'static str) -> Option<Error> {
        let call = self.calls.fetch_add(1, Ordering::SeqCst);
        if call == self.nth.load(Ordering::SeqCst) {
            return Some(anyhow!("injected failure of call {call}: {method}"));
        }
        let mut failing = self.failing.lock();
        let passes = failing.get_mut(method)?;
        if *passes > 0 {
            *passes -= 1;
            return None;
        }
        Some(anyhow!("injected failure of {method}"))
    }
}
