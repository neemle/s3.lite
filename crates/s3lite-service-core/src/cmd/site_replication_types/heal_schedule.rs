use crate::prelude::*;
use crate::cmd::site_replication_types::constants::SITE_HEAL_TIME_INTERVAL;

/// How often the healing runs and how long a refresh may take before it is logged.
#[derive(Clone, Copy, Debug)]
pub struct HealSchedule {
    pub interval: Duration,
    pub slow_refresh: Duration,
}

impl Default for HealSchedule {
    fn default() -> Self {
        Self { interval: SITE_HEAL_TIME_INTERVAL, slow_refresh: Duration::from_secs(10) }
    }
}
