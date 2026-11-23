
// What became of one version of an entry.
pub enum VersionOutcome {
    // The version was healed or failed to heal, and the result was reported.
    Reported,
    // The version was skipped, or no longer exists: queueing happens across namespace.
    NotFound,
    // The healing was canceled.
    Canceled,
}
