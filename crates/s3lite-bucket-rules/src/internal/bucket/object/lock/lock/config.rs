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
use crate::internal::bucket::object::lock::lock::constants::ENABLED;
use crate::internal::bucket::object::lock::lock::lock_object::lock_log_if;
use crate::internal::bucket::object::lock::lock::retention::Retention;
use crate::internal::bucket::object::lock::lock::config_rule::ConfigRule;

/// Config - object lock configuration specified in
/// https://docs.aws.amazon.com/AmazonS3/latest/API/Type_API_ObjectLockConfiguration.html
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "ObjectLockConfiguration")]
pub struct Config {
    #[serde(rename = "@xmlns", default, skip_serializing_if = "String::is_empty")]
    pub xmlns: String,
    #[serde(rename = "ObjectLockEnabled", default)]
    pub object_lock_enabled: String,
    #[serde(rename = "Rule", default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<ConfigRule>,
}

impl std::fmt::Display for Config {
    /// String returns the human readable format of object lock configuration, used in audit logs.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let config = self;
        let mut parts: Vec<String> = vec![format!("Enabled: {}", config.enabled())];
        if let Some(rule) = &config.rule {
            if !rule.default_retention.mode.0.is_empty() {
                parts.push(format!("Mode: {}", rule.default_retention.mode));
            }
            if let Some(days) = rule.default_retention.days {
                parts.push(format!("Days: {}", days));
            }
            if let Some(y) = rule.default_retention.years {
                parts.push(format!("Years: {}", y));
            }
        }
        write!(f, "{}", parts.join(", "))
    }
}

impl Config {
/// Enabled returns true if config.ObjectLockEnabled is set to Enabled
    pub fn enabled(&self) -> bool {
        self.object_lock_enabled == ENABLED
    }

/// UnmarshalXML - decodes XML data.
    pub fn unmarshal_xml(&mut self, xml_str: &str) -> Result<()> {
        // Make subtype to avoid recursive UnmarshalXML().
        let parsed_config: Config = quick_xml::de::from_str(xml_str)?;

        if parsed_config.object_lock_enabled != ENABLED {
            return Err(anyhow!("only 'Enabled' value is allowed to ObjectLockEnabled element"));
        }
        if let Some(rule) = &parsed_config.rule {
            rule.default_retention.validate()?;
        }

        *self = parsed_config;
        Ok(())
    }

/// ToRetention - convert to Retention type.
    pub fn to_retention(&self) -> Retention {
        let config = self;
        let mut retention = Retention {
            lock_enabled: config.object_lock_enabled == ENABLED,
            ..Default::default()
        };
        if let Some(rule) = &config.rule {
            retention.mode = rule.default_retention.mode.clone();

            let now = match utc_now_ntp() {
                Ok(now) => now,
                Err(error) => {
                    lock_log_if(error);
                    // Do not change any configuration
                    // upon NTP failure.
                    return retention;
                }
            };

            if let Some(days) = rule.default_retention.days {
                retention.validity = (now.0 + chrono::Days::new(days)) - now.0;
            } else {
                let years = rule.default_retention.years.unwrap_or(0) as u32;
                retention.validity = (now.0 + chrono::Months::new(years * 12)) - now.0;
            }
        }

        retention
    }
}
