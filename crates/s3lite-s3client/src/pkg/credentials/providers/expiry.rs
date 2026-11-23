use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::base::Result;
use std::time::Duration;
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use crate::pkg::credentials::credentials::{Provider, Value};
use crate::types::ErrorResponse;
use crate::xml;

// ---------------------------------------------------------------------------------------------
// helpers

/// Expiry (Go: credentials.Expiry) -- when the cached credentials expire.
#[derive(Debug, Default)]
pub(crate) struct Expiry(pub(super) Mutex<Option<Timestamp>>);

impl Clone for Expiry {
    fn clone(&self) -> Self {
        Expiry(Mutex::new(*self.0.lock()))
    }
}

impl Expiry {
/// SetExpiration sets the expiration IsExpired will check. Window is used to compute the
    /// expiry (a fraction of the remaining lifetime).
    pub(crate) fn set_expiration(&self, expiration: Timestamp, window: f64) {
        let now = Timestamp::now();
        let life = expiration.signed_duration_since(*now);
        let adj = chrono::Duration::milliseconds((life.num_milliseconds() as f64 * window) as i64);
        *self.0.lock() = Some(now + adj);
    }

/// IsExpired returns if the credentials are expired.
    pub(crate) fn is_expired(&self) -> bool {
        self.0.lock().is_none_or(|expiry| Timestamp::now() >= expiry)
    }
}
