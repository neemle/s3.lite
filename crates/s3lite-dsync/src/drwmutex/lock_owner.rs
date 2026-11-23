use crate::drwmutex::LockRequest;

/// Who asks for a lock: the request id and where from.
#[derive(Debug, Clone, Copy)]
pub struct LockOwner<'a> {
    pub id: &'a str,
    pub source: &'a str,
}

impl<'a> LockOwner<'a> {
pub(crate) fn request(self, is_read_lock: bool) -> LockRequest<'a> {
        LockRequest { id: self.id, source: self.source, is_read_lock }
    }
}
