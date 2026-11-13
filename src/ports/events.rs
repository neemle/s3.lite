//! Event-target ports. Replace Go `event.Target`/`event.TargetStore` (internal/event/targetlist.go),
//! `store.Target`/`store.Store` (internal/store/store.go) and lambda `event.Target`
//! (internal/config/lambda/event/targetlist.go).
pub use crate::internal::config::lambda::event::Target as LambdaTarget;
use crate::internal::event::*;
use crate::internal::store;
use crate::internal::store::Key;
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

// Target - store target interface
pub trait StoreTarget: Send + Sync {
    fn Name(&self) -> String;
    fn SendFromStore(&self, key: Key) -> Result<()>;
}

// Store - Used to persist items.
pub trait Store<I>: Send + Sync {
    fn Put(&self, item: I) -> Result<Key>;
    fn PutMultiple(&self, item: Vec<I>) -> Result<Key>;
    fn Get(&self, key: &Key) -> Result<I>;
    fn GetMultiple(&self, key: &Key) -> Result<Vec<I>>;
    fn GetRaw(&self, key: &Key) -> Result<Vec<u8>>;
    fn PutRaw(&self, b: Vec<u8>) -> Result<Key>;
    fn Len(&self) -> i32;
    fn List(&self) -> Vec<Key>;
    fn Del(&self, key: &Key) -> Result<()>;
    fn Open(&self) -> Result<()>;
    fn Delete(&self) -> Result<()>;
}
