use parking_lot::Mutex as PMutex;
use crate::dsync::Dsync;
use crate::utils::backoff_wait;
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use crate::lock_args::LockArgs;
use crate::locker::NetLocker;
use rand::RngExt;
use anyhow::anyhow;
use crate::prelude::Result;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use crate::drwmutex::options::Options;
use crate::drwmutex::lock_request::LockRequest;

impl LockAttempt<'_> {
// The trace line of an attempt.
    pub(super) fn describe(&self, opts: &Options, clients: usize) -> String {
        format!(
            "lockBlocking {}/{} for {:?}: lockType readLock({}), additional opts: {:?}, quorum: {}, tolerance: {}, lockClients: {}\n",
            self.req.id, self.req.source, self.names, self.req.is_read_lock, opts, self.quorum, self.tolerance, clients
        )
    }
}

/// One attempt to acquire a lock on `names` from the lockers: `quorum` grants are needed, up to `tolerance` refusals
/// are survived.
#[derive(Debug, Clone, Copy)]
pub struct LockAttempt<'a> {
    pub req: LockRequest<'a>,
    pub tolerance: isize,
    pub quorum: isize,
    pub names: &'a [String],
}
