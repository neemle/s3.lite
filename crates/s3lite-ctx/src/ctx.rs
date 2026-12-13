//! The context type itself.

use crate::node::{Node, Slot};
use crate::{timer, CtxError};
use anyhow::Error;
use std::any::TypeId;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;
use tokio_util::sync::{CancellationToken, WaitForCancellationFutureOwned};

/// Cancellation context: cheap to clone, all clones share one state.
#[derive(Clone)]
pub struct Ctx {
    token: CancellationToken,
    node: Arc<Node>,
}

impl Default for Ctx {
    fn default() -> Ctx {
        Ctx::background()
    }
}

impl std::fmt::Debug for Ctx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ctx")
            .field("err", &self.err())
            .field("deadline", &self.deadline())
            .finish()
    }
}

impl From<CancellationToken> for Ctx {
    fn from(token: CancellationToken) -> Ctx {
        Ctx {
            token,
            node: Arc::new(Node::new(true)),
        }
    }
}

impl From<&CancellationToken> for Ctx {
    fn from(token: &CancellationToken) -> Ctx {
        Ctx::from(token.clone())
    }
}

impl From<&Ctx> for CancellationToken {
    fn from(ctx: &Ctx) -> CancellationToken {
        ctx.to_token()
    }
}

impl From<Ctx> for CancellationToken {
    fn from(ctx: Ctx) -> CancellationToken {
        ctx.to_token()
    }
}

impl Ctx {
    /// A context that is never cancelled by anyone but its own holders.
    pub fn background() -> Ctx {
        Ctx::from(CancellationToken::new())
    }

    fn derive(&self, mut node: Node, token: CancellationToken) -> Ctx {
        node.parent = Some(self.clone());
        Ctx {
            token,
            node: Arc::new(node),
        }
    }

    /// A context cancelled when `self` is cancelled or when the child itself is cancelled.
    pub fn child(&self) -> Ctx {
        self.derive(Node::new(true), self.token.child_token())
    }

    /// A child that also ends once `timeout` has elapsed.
    pub fn with_timeout(&self, timeout: Duration) -> Ctx {
        self.with_deadline(Instant::now() + timeout)
    }

    /// A child that also ends at `at` (never later than the parent's own deadline).
    pub fn with_deadline(&self, at: Instant) -> Ctx {
        let at = self.deadline().map_or(at, |parent| parent.min(at));
        let mut node = Node::new(true);
        node.deadline = Some(at);
        let ctx = self.derive(node, self.token.child_token());
        if Instant::now() >= at {
            ctx.finish(CtxError::DeadlineExceeded, None);
        } else {
            timer::arm(&ctx, at);
        }
        ctx
    }

    /// A context that keeps the values of `self` but ignores its cancellation and deadline.
    pub fn without_cancel(&self) -> Ctx {
        self.derive(Node::new(false), CancellationToken::new())
    }

    /// A child carrying `value`, found again by [`Ctx::value`] with the same type.
    pub fn with_value<V: Send + Sync + 'static>(&self, value: V) -> Ctx {
        let mut node = Node::new(true);
        node.slot = Some(Slot {
            key: TypeId::of::<V>(),
            val: Arc::new(value),
        });
        self.derive(node, self.token.child_token())
    }

    /// The nearest value of type `V` stored by `with_value`.
    pub fn value<V: Clone + 'static>(&self) -> Option<V> {
        let key = TypeId::of::<V>();
        let mut current = Some(self);
        while let Some(ctx) = current {
            let hit = ctx
                .node
                .slot
                .as_ref()
                .filter(|entry| entry.key == key)
                .and_then(|entry| entry.val.downcast_ref::<V>());
            if let Some(value) = hit {
                return Some(value.clone());
            }
            current = ctx.node.parent.as_ref();
        }
        None
    }

    /// Cancels this context and every context derived from it.
    pub fn cancel(&self) {
        self.finish(CtxError::Canceled, None);
    }

    /// Cancels like [`Ctx::cancel`] and records `cause` when there is one (the first cancellation wins).
    pub fn cancel_with_cause(&self, cause: Option<Error>) {
        self.finish(CtxError::Canceled, cause);
    }

    pub(crate) fn finish(&self, reason: CtxError, cause: Option<Error>) {
        // A second canceller returns from `set` only once the first one's outcome is readable.
        let _ = self.node.outcome.set((reason, cause.map(Arc::new)));
        self.token.cancel();
    }

    pub(crate) fn token(&self) -> &CancellationToken {
        &self.token
    }

    /// A token cancelled exactly when this context ends, for APIs that take a `CancellationToken`.
    pub fn to_token(&self) -> CancellationToken {
        self.token.child_token()
    }

    /// Resolves once the context has ended (immediately if it already has).
    pub fn cancelled(&self) -> WaitForCancellationFutureOwned {
        self.token.clone().cancelled_owned()
    }

    /// Whether the context has been cancelled or its deadline has passed.
    pub fn is_cancelled(&self) -> bool {
        self.err().is_some()
    }

    /// Why the context ended; `None` while it is live.
    pub fn err(&self) -> Option<CtxError> {
        if let Some((reason, _)) = self.node.outcome.get() {
            return Some(*reason);
        }
        if let Some(reason) = self.node.inherited_parent().and_then(Ctx::err) {
            return Some(reason);
        }
        if self.node.deadline.is_some_and(|at| Instant::now() >= at) {
            self.finish(CtxError::DeadlineExceeded, None);
            return self.node.outcome.get().map(|(reason, _)| *reason);
        }
        self.token.is_cancelled().then_some(CtxError::Canceled)
    }

    /// The error handed to [`Ctx::cancel_with_cause`], else the plain reason; `None` while the context is live.
    pub fn cause(&self) -> Option<Arc<Error>> {
        let reason = self.err()?;
        self.recorded_cause().or_else(|| Some(Arc::new(Error::new(reason))))
    }

    /// [`Ctx::cause`] as an owned `anyhow::Error` (message and source chain are the cause's).
    pub fn cause_err(&self) -> Option<Error> {
        self.cause().map(|cause| Error::new(SharedCause(cause)))
    }

    fn recorded_cause(&self) -> Option<Arc<Error>> {
        if let Some(cause) = self.node.outcome.get().and_then(|(_, cause)| cause.as_ref()) {
            return Some(cause.clone());
        }
        self.node.inherited_parent().and_then(Ctx::recorded_cause)
    }

    /// The instant at which the context ends by itself, inherited from the parent chain.
    pub fn deadline(&self) -> Option<Instant> {
        self.node
            .deadline
            .or_else(|| self.node.inherited_parent().and_then(Ctx::deadline))
    }
}

/// A cause handed out to several observers: shares the error behind the `Arc`.
struct SharedCause(Arc<Error>);

impl std::fmt::Debug for SharedCause {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&*self.0, f)
    }
}

impl std::fmt::Display for SharedCause {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&*self.0, f)
    }
}

impl std::error::Error for SharedCause {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        let inner: &(dyn std::error::Error + Send + Sync + 'static) = (*self.0).as_ref();
        Some(inner)
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
#[path = "ctx/cancel_race_tests.rs"]
mod cancel_race_tests;
