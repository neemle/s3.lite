use crate::internal::bucket::object::lock::lock::ntp_clock::*;
use s3lite_time::Timestamp;
use crate::internal::bucket::object::lock::lock::utc_now_ntp;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::sync::LazyLock;
use crate::internal::{amztime, logger};
use crate::domain::kernel::global_context::GLOBAL_CONTEXT;
use std::collections::HashMap;
use chrono::Utc;
use crate::internal::bucket::object::lock::lock::ntp_clock::utc_now_ntp;
use crate::internal::bucket::object::lock::lock::lock_object::lock_log_if;
use crate::internal::bucket::object::lock::lock::ret_mode::RetMode;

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
