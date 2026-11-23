use crate::*;

/// What a worker of the persistence of the failed objects woke up for.
pub(super) enum MrfEvent {
    Tick,
    Canceled,
    Received(Option<MRFReplicateEntry>),
}
