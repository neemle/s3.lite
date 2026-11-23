use rand::TryRng as _;
use subtle::ConstantTimeEq;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;
use chrono::{TimeZone, Utc};
use std::io::Read;
use crate::jwt;

/// crypto/rand.Reader
pub(super) struct RandReader;

impl Read for RandReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        rand::rngs::SysRng.try_fill_bytes(buffer).map(|()| buffer.len()).map_err(std::io::Error::other)
    }
}
