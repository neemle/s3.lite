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
use crate::internal::bucket::object::lock::lock::lock_object::err_of;
use crate::internal::bucket::object::lock::lock::object_lock_error::ObjectLockError;

/// RetentionDate is a embedded type containing time.Time to unmarshal
/// Date in Retention
#[derive(Debug, Clone, Default)]
pub struct RetentionDate {
    pub time: Option<Timestamp>,
}

impl RetentionDate {
pub fn is_zero(&self) -> bool {
        self.time.is_none()
    }

pub fn before(&self, time: Timestamp) -> bool {
        self.time.is_none_or(|x| x < time)
    }

/// UnmarshalXML parses date from Retention and validates date format
    pub fn unmarshal_xml(&mut self, date_str: &str) -> Result<()> {
        // While AWS documentation mentions that the date specified
        // must be present in ISO 8601 format, in reality they allow
        // users to provide RFC 3339 compliant dates.
        let Ok(ret_date) = amztime::iso8601_parse(date_str) else {
            return Err(err_of(&ObjectLockError::InvalidRetentionDate));
        };

        *self = RetentionDate { time: Some(ret_date) };
        Ok(())
    }

/// MarshalXML encodes expiration date if it is non-zero and encodes
    /// empty string otherwise
    pub fn marshal_xml(&self) -> Option<String> {
        self.time.map(amztime::iso8601_format)
    }
}

impl Serialize for RetentionDate {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        match self.marshal_xml() {
            Some(value) => serializer.serialize_str(&value),
            None => serializer.serialize_str(""),
        }
    }
}

impl<'de> Deserialize<'de> for RetentionDate {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let mut date = RetentionDate::default();
        date.unmarshal_xml(&text).map_err(serde::de::Error::custom)?;
        Ok(date)
    }
}
