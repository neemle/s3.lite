use s3lite_time::Timestamp;
use crate::internal::bucket::object::lock::lock::utc_now_ntp;
use crate::internal::bucket::object::lock::lock::lock_log_if;
use crate::internal::bucket::object::lock::lock::RetMode;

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
        let now = match utc_now_ntp() {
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
