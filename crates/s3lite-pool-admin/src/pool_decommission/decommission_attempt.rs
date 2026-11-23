
// How one attempt to move the data of a version went.
pub enum DecommissionAttempt {
    Moved,
    // The version is gone, or was overwritten by a client; there is nothing to move.
    Ignored,
    Failed { retry: bool },
}
