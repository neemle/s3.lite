//! Event-target ports. Replace Go `event.Target`/`event.TargetStore` (internal/event/targetlist.go),
//! `store.Target`/`store.Store` (internal/store/store.go) and lambda `event.Target`
//! (internal/config/lambda/event/targetlist.go).
pub use crate::internal::config::lambda::event::Target as LambdaTarget;
use crate::internal::event::*;
use crate::internal::store;
use crate::prelude::*;

// Target - event target interface
pub trait EventTarget: Send + Sync {
    fn ID(&self) -> TargetID;
    fn IsActive(&self) -> Result<bool>;
    fn Save(&self, e: Event) -> Result<()>;
    fn SendFromStore(&self, key: store::Key) -> Result<()>;
    fn Close(&self) -> Result<()>;
    fn Store(&self) -> Option<&dyn store::Store<Event>>;
}

// TargetStore is a shallow version of a target.Store
pub trait TargetStore: Send + Sync {
    fn Len(&self) -> usize;
}

// Store and its target interface (Go `store.Target` / `store.Store`) are owned by crate `s3lite-logger`, which
// holds the retrying queue store; this module keeps the old paths.
pub use s3lite_logger::internal::store::{Store, StoreTarget};
