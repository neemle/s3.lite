use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;
use tonic::Status;

/// What the fault decorator of a site does to the calls of its peers: calls are recorded, delayed and failed by name
/// (`join`, `edit_peer`, `remove_peer`, `edit_state`, `meta_info`, `replicate_iam_item`, `iam_revisions`, `bucket_op`,
/// `replicate_bucket_meta`, `idp_settings`, `net_perf`, `dev_null`, `info`).
#[derive(Default)]
pub struct Faults {
    pub(super) failures: Mutex<HashMap<String, Status>>,
    pub(super) later_failures: Mutex<HashMap<String, (usize, Status)>>,
    pub(super) delay: Mutex<Duration>,
    pub(super) calls: Mutex<Vec<String>>,
    pub(super) s3_failing: std::sync::atomic::AtomicBool,
}

impl Faults {
/// The next calls of `call` fail with `status`.
    pub fn fail(&self, call: &str, status: Status) {
        self.failures.lock().unwrap().insert(call.to_string(), status);
    }

/// The calls of `call` fail with `status` once `skip` calls of it went through.
    pub fn fail_after(&self, call: &str, skip: usize, status: Status) {
        self.later_failures.lock().unwrap().insert(call.to_string(), (skip, status));
    }

/// Every call waits `delay` before it is answered.
    pub fn delay_all(&self, delay: Duration) {
        *self.delay.lock().unwrap() = delay;
    }

/// The S3 front of the site answers every call with a server error (the RPC keeps working).
    pub fn fail_s3(&self, failing: bool) {
        self.s3_failing.store(failing, std::sync::atomic::Ordering::SeqCst);
    }

/// Removes all failures and the delay.
    pub fn heal(&self) {
        self.failures.lock().unwrap().clear();
        self.later_failures.lock().unwrap().clear();
        *self.delay.lock().unwrap() = Duration::ZERO;
        self.s3_failing.store(false, std::sync::atomic::Ordering::SeqCst);
    }

/// The calls that reached the site, in order.
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

/// How many times `call` reached the site.
    pub fn count(&self, call: &str) -> usize {
        self.calls.lock().unwrap().iter().filter(|name| name.as_str() == call).count()
    }

pub(super) async fn gate(&self, call: &str) -> Result<(), Status> {
        self.calls.lock().unwrap().push(call.to_string());
        let delay = *self.delay.lock().unwrap();
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        if let Some((skip, status)) = self.later_failures.lock().unwrap().get_mut(call) {
            if *skip > 0 {
                *skip -= 1;
            } else {
                return Err(status.clone());
            }
        }
        match self.failures.lock().unwrap().get(call) {
            Some(status) => Err(status.clone()),
            None => Ok(()),
        }
    }
}
