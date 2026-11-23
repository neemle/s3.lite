use s3lite_bucket_rules::internal::event::{Event, TargetID};
use crate::prelude::Result;
use crate::internal::store;

// Target - event target interface (Go `event.Target`); the root crate re-exports it as `ports::events::EventTarget`.
pub trait EventTarget: Send + Sync {
    fn id(&self) -> TargetID;
    fn is_active(&self) -> Result<bool>;
    fn save(&self, event: Event) -> Result<()>;
    fn send_from_store(&self, key: store::Key) -> Result<()>;
    fn close(&self) -> Result<()>;
    fn store(&self) -> Option<&dyn store::Store<Event>>;
}
