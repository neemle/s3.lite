use crate::env::*;
use s3lite_services::prelude::*;
use crate::object_pool::fixture::{PoolShape, TestServer};
use s3lite_ctx::{Ctx, CtxError};
use crate::object_pool::locks_tests::step::Step;
use crate::object_pool::locks_tests::script::Script;

pub(super) struct ScriptedLock {
    pub(super) name: &'static str,
    pub(super) script: Arc<Script>,
}

impl ScriptedLock {
async fn take(&self, kind: &str, ctx: &Ctx) -> Result<LockContext> {
        self.script.note(format!("{kind} {}", self.name));
        match self.script.next(self.name) {
            Step::Grant => {}
            Step::GrantAfter(millis) => tokio::time::sleep(Duration::from_millis(millis)).await,
            Step::TimedOut => return Err(Error::from(OperationTimedOut {})),
            Step::TimedOutAfter(millis) => {
                tokio::time::sleep(Duration::from_millis(millis)).await;
                return Err(Error::from(OperationTimedOut {}));
            }
            Step::Refuse => return Err(anyhow!("the lock service is down")),
            Step::Lost => return Err(Error::from(CtxError::Canceled)),
            Step::UntilCanceled => {
                ctx.cancelled().await;
                return Err(Error::from(OperationTimedOut {}));
            }
        }
        Ok(LockContext { ctx: ctx.clone(), cancel: Some(Arc::new(|| {})) })
    }
}

#[async_trait::async_trait]
impl RWLocker for ScriptedLock {
    async fn get_lock(&self, ctx: &Ctx, _timeout: &DynamicTimeout) -> Result<LockContext> {
        self.take("lock", ctx).await
    }

    fn unlock_exclusive(&self, _lk_ctx: LockContext) {
        self.script.note(format!("unlock {}", self.name));
    }

    async fn get_r_lock(&self, ctx: &Ctx, _timeout: &DynamicTimeout) -> Result<LockContext> {
        self.take("rlock", ctx).await
    }

    fn r_unlock(&self, _lk_ctx: LockContext) {
        self.script.note(format!("runlock {}", self.name));
    }
}
