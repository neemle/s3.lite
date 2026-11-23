use std::time::Duration;

// Timeouts are timeouts for specific operations.
#[derive(Debug, Clone, Copy, Default)]
pub struct Timeouts {
    // Acquire - tolerance limit to wait for lock acquisition before.
    pub acquire: Duration,

    // RefreshCall - timeout for the refresh call
    pub refresh_call: Duration,

    // UnlockCall - timeout for the unlock call
    pub unlock_call: Duration,

    // ForceUnlockCall - timeout for the force unlock call
    pub force_unlock_call: Duration,
}
