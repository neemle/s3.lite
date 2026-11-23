
/// Who asks for a lock: the request id, where from, and whether it is a read lock.
#[derive(Debug, Clone, Copy)]
pub struct LockRequest<'a> {
    pub id: &'a str,
    pub source: &'a str,
    pub is_read_lock: bool,
}
