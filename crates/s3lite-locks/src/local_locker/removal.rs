
/// What removing one entry of the lock table found.
pub enum Removal {
    /// Nothing is held on the resource.
    NotHeld,
    /// The resource is held, but not by a lock of the kind the unlock names.
    OtherKind,
    /// No holder has the uid (and the owner, when given): perhaps removed in a previous run.
    NoMatch,
    Removed,
}
