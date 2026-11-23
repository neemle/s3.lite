
/// creationState is the outcome of re-reading a queued delete-marker creation
/// against the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CreationState(pub i32);
