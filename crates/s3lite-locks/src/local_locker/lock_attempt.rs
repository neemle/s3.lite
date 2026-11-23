
/// What a lock attempt under the mutex decided: an answer, or "wait once for a listing recovery to finish and look again".
pub enum LockAttempt {
    Settled(bool),
    AwaitListingRecovery,
}
