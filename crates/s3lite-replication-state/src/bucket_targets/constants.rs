use crate::prelude::*;

pub const DEFAULT_HEALTH_CHECK_DURATION: Duration = Duration::from_secs(5);

// default interval for reload of all remote target endpoints
pub const DEFAULT_HEALTH_CHECK_RELOAD_DURATION: Duration = Duration::from_secs(30 * 60);
