use crate::prelude::Result;
use crate::{Dsync, LockArgs, NetLocker, Timeouts};
use parking_lot::Mutex;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum Operation {
    ReadLock,
    WriteLock,
    ReadUnlock,
    WriteUnlock,
    Refresh,
    ForceUnlock,
}

#[derive(Clone, Copy)]
pub(super) enum Reply {
    Grant,
    Refuse,
    Error,
    Delay(Duration),
    RefuseAfter(Duration),
    Panic,
}

#[derive(Default)]
pub(super) struct Locker {
    replies: Mutex<HashMap<Operation, VecDeque<Reply>>>,
    calls: Mutex<Vec<(Operation, LockArgs)>>,
    called: Notify,
}

impl Locker {
    pub(super) fn reply(&self, operation: Operation, replies: impl IntoIterator<Item = Reply>) {
        self.replies.lock().entry(operation).or_default().extend(replies);
    }

    pub(super) fn calls(&self, operation: Operation) -> Vec<LockArgs> {
        self.calls
            .lock()
            .iter()
            .filter(|(actual, _)| *actual == operation)
            .map(|(_, args)| args.clone())
            .collect()
    }

    pub(super) async fn wait_for(&self, operation: Operation, calls: usize) {
        while self.calls(operation).len() < calls {
            self.called.notified().await;
        }
    }

    async fn handle(&self, operation: Operation, ctx: CancellationToken, args: LockArgs) -> Result<bool> {
        self.calls.lock().push((operation, args));
        self.called.notify_one();
        let reply = self
            .replies
            .lock()
            .get_mut(&operation)
            .and_then(VecDeque::pop_front)
            .unwrap_or(Reply::Grant);
        match reply {
            Reply::Grant => Ok(true),
            Reply::Refuse => Ok(false),
            Reply::Error => Err(anyhow::anyhow!("locker is unavailable")),
            Reply::Delay(duration) | Reply::RefuseAfter(duration) => {
                tokio::select! {
                    _ = tokio::time::sleep(duration) => Ok(matches!(reply, Reply::Delay(_))),
                    _ = ctx.cancelled() => Err(anyhow::anyhow!("locker call canceled")),
                }
            }
            Reply::Panic => panic!("locker task failed"),
        }
    }
}

pub(super) const TEST_TIMEOUTS: Timeouts = Timeouts {
    acquire: Duration::from_millis(20),
    refresh_call: Duration::from_millis(30),
    unlock_call: Duration::from_millis(70),
    force_unlock_call: Duration::from_millis(50),
};

pub(super) fn client(lockers: Vec<Option<Arc<Locker>>>) -> Arc<Dsync> {
    Arc::new(Dsync {
        get_lockers: Arc::new(move || {
            let lockers = lockers
                .iter()
                .map(|locker| locker.clone().map(|locker| locker as Arc<dyn NetLocker>))
                .collect();
            (lockers, "owner-node".to_owned())
        }),
        timeouts: TEST_TIMEOUTS,
    })
}

#[async_trait::async_trait]
impl NetLocker for Locker {
    async fn r_lock(&self, ctx: CancellationToken, args: LockArgs) -> Result<bool> {
        self.handle(Operation::ReadLock, ctx, args).await
    }

    async fn lock_exclusive(&self, ctx: CancellationToken, args: LockArgs) -> Result<bool> {
        self.handle(Operation::WriteLock, ctx, args).await
    }

    async fn r_unlock(&self, ctx: CancellationToken, args: LockArgs) -> Result<bool> {
        self.handle(Operation::ReadUnlock, ctx, args).await
    }

    async fn unlock_exclusive(&self, ctx: CancellationToken, args: LockArgs) -> Result<bool> {
        self.handle(Operation::WriteUnlock, ctx, args).await
    }

    async fn refresh(&self, ctx: CancellationToken, args: LockArgs) -> Result<bool> {
        self.handle(Operation::Refresh, ctx, args).await
    }

    async fn force_unlock(&self, ctx: CancellationToken, args: LockArgs) -> Result<bool> {
        self.handle(Operation::ForceUnlock, ctx, args).await
    }

    fn string(&self) -> String {
        "test locker".into()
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
