//! Shared state of one context in the parent chain.

use crate::{Ctx, CtxError};
use anyhow::Error;
use std::any::{Any, TypeId};
use std::sync::{Arc, OnceLock};
use tokio::time::Instant;

pub(crate) struct Slot {
    pub(crate) key: TypeId,
    pub(crate) val: Arc<dyn Any + Send + Sync>,
}

pub(crate) struct Node {
    pub(crate) parent: Option<Ctx>,
    /// Whether cancellation, deadline and cause are inherited from `parent` (false after `without_cancel`).
    pub(crate) inherit: bool,
    pub(crate) reason: OnceLock<CtxError>,
    pub(crate) cause: OnceLock<Arc<Error>>,
    pub(crate) deadline: Option<Instant>,
    pub(crate) slot: Option<Slot>,
}

impl Node {
    pub(crate) fn new(parent: Option<Ctx>, inherit: bool) -> Node {
        Node {
            parent,
            inherit,
            reason: OnceLock::new(),
            cause: OnceLock::new(),
            deadline: None,
            slot: None,
        }
    }

    pub(crate) fn inherited_parent(&self) -> Option<&Ctx> {
        self.parent.as_ref().filter(|_| self.inherit)
    }
}
