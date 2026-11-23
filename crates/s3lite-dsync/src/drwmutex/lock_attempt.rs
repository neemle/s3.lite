use crate::drwmutex::Options;
use crate::drwmutex::LockRequest;

impl LockAttempt<'_> {
// The trace line of an attempt.
    pub(super) fn describe(&self, opts: &Options, clients: usize) -> String {
        format!(
            "lockBlocking {}/{} for {:?}: lockType readLock({}), additional opts: {:?}, quorum: {}, tolerance: {}, lockClients: {}\n",
            self.req.id, self.req.source, self.names, self.req.is_read_lock, opts, self.quorum, self.tolerance, clients
        )
    }
}

/// One attempt to acquire a lock on `names` from the lockers: `quorum` grants are needed, up to `tolerance` refusals
/// are survived.
#[derive(Debug, Clone, Copy)]
pub struct LockAttempt<'a> {
    pub req: LockRequest<'a>,
    pub tolerance: isize,
    pub quorum: isize,
    pub names: &'a [String],
}
