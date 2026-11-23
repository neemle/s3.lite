
// objectLockRequest is one object lock that lockObjects takes.
#[derive(Clone, Default)]
pub struct ObjectLockRequest {
    pub bucket: String,
    pub object: String,
    pub write: bool,
}
