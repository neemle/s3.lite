use std::any::Any;

// The record a write stores, or the end of the write when the operation turned out to need no write.
pub(super) enum Prepared<'record> {
    Record(&'record mut (dyn Any + Send + Sync)),
    Finished,
}
