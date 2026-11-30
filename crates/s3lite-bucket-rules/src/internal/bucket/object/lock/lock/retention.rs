use s3lite_time::Timestamp;
use crate::internal::bucket::object::lock::lock::utc_now_ntp;
use crate::internal::bucket::object::lock::lock::lock_log_if;
use crate::internal::bucket::object::lock::lock::RetMode;
use crate::prelude::Result;

/// Retention - bucket level retention configuration.
#[derive(Debug, Clone)]
pub struct Retention {
    pub mode: RetMode,
    pub validity: chrono::Duration,
    pub lock_enabled: bool,
}

impl Default for Retention {
    fn default() -> Self {
        Retention { mode: RetMode::default(), validity: chrono::Duration::zero(), lock_enabled: false }
    }
}

impl Retention {
/// Retain - check whether given date is retainable by validity time.
    pub fn retain(&self, created: Timestamp) -> bool {
        self.retain_with_clock(created, &utc_now_ntp)
    }

    pub(super) fn retain_with_clock(&self, created: Timestamp, clock: &dyn Fn() -> Result<Timestamp>) -> bool {
        let now = match clock() {
            Ok(now) => now,
            Err(error) => {
                lock_log_if(error);
                // Retain
                return true;
            }
        };
        created + self.validity > now
    }
}
