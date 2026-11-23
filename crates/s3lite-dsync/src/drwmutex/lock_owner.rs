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
use crate::drwmutex::lock_request::LockRequest;

/// Who asks for a lock: the request id and where from.
#[derive(Debug, Clone, Copy)]
pub struct LockOwner<'a> {
    pub id: &'a str,
    pub source: &'a str,
}

impl<'a> LockOwner<'a> {
pub(crate) fn request(self, is_read_lock: bool) -> LockRequest<'a> {
        LockRequest { id: self.id, source: self.source, is_read_lock }
    }
}
