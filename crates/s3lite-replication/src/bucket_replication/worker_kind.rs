
/// The kinds of workers of the pool.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WorkerKind {
    /// The workers of the objects and deletes of the regular queue.
    Standard,
    /// The static workers of the large objects.
    Large,
    /// The workers of the objects that could not be queued to the other workers.
    Mrf,
}

impl WorkerKind {
    /// The text and the tag of the log entry of a task that is neither an object nor a delete.
    pub(super) fn unknown_task(self) -> (&'static str, &'static str) {
        match self {
            Self::Mrf => ("unknown mrf replication type: unknown", "unknown-mrf-replicate-type"),
            Self::Standard | Self::Large => ("unknown replication type: unknown", "unknown-replicate-type"),
        }
    }
}

#[cfg(test)]
mod tests;
