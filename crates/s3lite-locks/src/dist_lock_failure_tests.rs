//! A distributed namespace lock that the lockers do not grant: the failure says whether the wait ran out or the caller gave up.
use anyhow::Result;
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_dsync::{LockArgs, NetLocker};
use s3lite_kernel::domain::kernel::dynamic_timeouts::new_dynamic_timeout;
use crate::new_ns_lock;
use s3lite_types::cmd::OperationTimedOut;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// A locker that grants no lock and releases everything.
struct Declines;

#[async_trait]
impl NetLocker for Declines {
    async fn r_lock(&self, _: CancellationToken, _: LockArgs) -> Result<bool> {
        Ok(false)
    }
    async fn lock_exclusive(&self, _: CancellationToken, _: LockArgs) -> Result<bool> {
        Ok(false)
    }
    async fn r_unlock(&self, _: CancellationToken, _: LockArgs) -> Result<bool> {
        Ok(true)
    }
    async fn unlock_exclusive(&self, _: CancellationToken, _: LockArgs) -> Result<bool> {
        Ok(true)
    }
    async fn refresh(&self, _: CancellationToken, _: LockArgs) -> Result<bool> {
        Ok(false)
    }
    async fn force_unlock(&self, _: CancellationToken, _: LockArgs) -> Result<bool> {
        Ok(true)
    }
    fn string(&self) -> String {
        "declines".to_string()
    }
    fn close(&self) -> Result<()> {
        Ok(())
    }
    fn is_online(&self) -> bool {
        true
    }
    fn is_local(&self) -> bool {
        false
    }
}

#[tokio::test]
async fn a_lock_the_lockers_do_not_grant_fails_as_timed_out_for_a_waiting_caller_and_as_cancelled_for_one_that_gave_up() {
    let lockers: Arc<dyn Fn() -> (Vec<Option<Arc<dyn NetLocker>>>, String) + Send + Sync> = Arc::new(|| (vec![Some(Arc::new(Declines) as Arc<dyn NetLocker>)], "owner".to_string()));
    let lock = new_ns_lock(true).new_ns_lock(lockers, "volume", "path");
    let timeout = new_dynamic_timeout(Duration::from_millis(40), Duration::from_millis(10));

    for read_lock in [false, true] {
        let error = if read_lock { lock.get_r_lock(&Ctx::background(), &timeout).await } else { lock.get_lock(&Ctx::background(), &timeout).await }.err().expect("the lockers refuse");
        assert!(error.downcast_ref::<OperationTimedOut>().is_some(), "{error}");
    }
    let gave_up = Ctx::background().child();
    gave_up.cancel();
    let error = lock.get_lock(&gave_up, &timeout).await.err().expect("a caller that gave up gets no lock");
    assert!(error.to_string().to_lowercase().contains("cancel"), "{error}");
}

#[tokio::test]
async fn a_lock_whose_caller_ran_out_of_time_fails_as_timed_out() {
    let late = Ctx::background().with_timeout(Duration::from_millis(10));
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert!(crate::lock_failure(&late).downcast_ref::<OperationTimedOut>().is_some());
}
