use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::base::Result;
use std::time::Duration;
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use crate::pkg::credentials::credentials::{Provider, Value};
use crate::types::ErrorResponse;
use crate::xml;

#[derive(Debug)]
pub(crate) struct HttpResp {
    pub status: u16,
    pub body: Vec<u8>,
}
