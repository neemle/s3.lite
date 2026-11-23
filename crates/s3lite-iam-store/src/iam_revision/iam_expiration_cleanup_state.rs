use std::sync::atomic::AtomicBool;

#[derive(Default)]
pub struct IamExpirationCleanupState {
    pub failed: AtomicBool,
}
