//! Event-target ports. Replace Go `event.Target`/`event.TargetStore` (internal/event/targetlist.go),
//! `store.Target`/`store.Store` (internal/store/store.go).
//! `EventTarget` and `TargetStore` are defined next to the target list in crate `s3lite-notify`.
pub use s3lite_notify::internal::event::{EventTarget, TargetStore};

// Store and its target interface (Go `store.Target` / `store.Store`) are owned by crate `s3lite-logger`, which
// holds the retrying queue store; this module keeps the old paths.
pub use s3lite_logger::internal::store::{Store, StoreTarget};
