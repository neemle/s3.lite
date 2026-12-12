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
    /// Why the context ended and the canceller's cause, recorded in one step: whoever sees the one sees the other.
    pub(crate) outcome: OnceLock<(CtxError, Option<Arc<Error>>)>,
    pub(crate) deadline: Option<Instant>,
    pub(crate) slot: Option<Slot>,
}

impl Node {
    pub(crate) fn new(inherit: bool) -> Node {
        Node {
            parent: None,
            inherit,
            outcome: OnceLock::new(),
            deadline: None,
            slot: None,
        }
    }

    pub(crate) fn inherited_parent(&self) -> Option<&Ctx> {
        self.parent.as_ref().filter(|_| self.inherit)
    }
}
