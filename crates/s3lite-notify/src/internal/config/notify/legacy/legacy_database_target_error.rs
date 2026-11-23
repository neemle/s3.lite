use crate::prelude::Result;
use std::time::Duration;
use crate::internal::config;
use crate::internal::config::{KV, KVS};
use crate::internal::event::target;

// LegacyDatabaseTargetError reports a pre-KV database notification target
// that cannot be migrated safely. It deliberately carries no configuration
// values so credentials cannot escape through startup logs.
#[derive(Clone, Debug, Default)]
pub struct LegacyDatabaseTargetError {
    pub subsystem: String,
    pub target: String,
    pub connection_key: String,
    pub invalid: bool,
}

impl LegacyDatabaseTargetError {
pub fn error(&self) -> String {
        if self.invalid {
            return format!(
                "{}:{} has invalid {} or target settings; fix the target before migrating to s3.lite",
                self.subsystem, self.target, self.connection_key
            );
        }
        format!(
            "{}:{} requires {}; discrete database connection fields are not migrated to s3.lite",
            self.subsystem, self.target, self.connection_key
        )
    }
}

impl std::fmt::Display for LegacyDatabaseTargetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}

impl std::error::Error for LegacyDatabaseTargetError {}
