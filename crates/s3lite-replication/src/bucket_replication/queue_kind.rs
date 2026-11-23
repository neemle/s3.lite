
/// What a full queue of the replication pool is about: a replica task (which also grows the workers of the failed
/// objects) or a delete task.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum QueueKind {
    Replicas,
    Deletes,
}
