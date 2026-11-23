use crate::cmd::*;
use crate::prelude::*;
use s3lite_urlkit as url;
use crate::internal::config::identity::ldap as idldap;
use crate::domain::kernel::net as gonet;
use crate::pkg::ldap as xldap;
use crate::internal::config::identity::plugin as idplugin;
use s3lite_time::Timestamp;
use crate::pkg::{policy, wildcard};
use http::Method;
use crate::cmd::rest_kit;
use crate::cmd::rest_kit::routes::{RouteReq, RouteTable};
use s3lite_types::reloc::iam::{EXP_CLAIM, LDAP_ACTUAL_USER, LDAP_ATTRIB_PREFIX, LDAP_USER, LDAP_USER_N};
use crate::cmd::rest_kit::{AdminCall, AdminErr, AdminResult, RestReq};
use crate::internal::{arn, auth, logger};
use crate::internal::config::identity::openid;
use crate::admin_types;
use s3lite_ctx::Ctx;
use sha2::{Digest, Sha256};
use crate::cmd::sts_handlers::sts_ldap_login_key_limiter_set_inner::StsLDAPLoginKeyLimiterSetInner;
use crate::cmd::sts_handlers::sts_ldap_login_key_limiter::StsLDAPLoginKeyLimiter;
use crate::cmd::sts_handlers::sts_ldap_login_key_reservation::StsLDAPLoginKeyReservation;

pub(crate) struct StsLDAPLoginKeyLimiterSet {
    pub mu: parking_lot::Mutex<StsLDAPLoginKeyLimiterSetInner>,
    pub refill_every: Duration,
    pub burst: i32,
    pub ttl: Duration,
}

impl StsLDAPLoginKeyLimiterSet {
pub fn reserve(self: &Arc<Self>, now: Timestamp, key: &str) -> Option<StsLDAPLoginKeyReservation> {
        let mut inner = self.mu.lock();

        let since_cleanup = (now - inner.last_cleanup).to_std().unwrap_or(Duration::ZERO);
        if inner.last_cleanup.is_zero() || since_cleanup >= self.ttl {
            self.cleanup(&mut inner, now);
            inner.last_cleanup = now;
        }

        let entry = self.entry_locked(&mut inner, now, key);
        self.refill_locked(now, entry);
        if entry.tokens < 1.0 {
            entry.last_seen = now;
            return None;
        }

        entry.tokens -= 1.0;
        entry.in_flight += 1;
        entry.last_seen = now;
        Some(StsLDAPLoginKeyReservation {
            set: self.clone(),
            entry: key.to_string(),
            finalized: false,
        })
    }

pub fn cleanup(&self, inner: &mut StsLDAPLoginKeyLimiterSetInner, now: Timestamp) {
        let ttl = self.ttl;
        inner.entries.retain(|_key, entry| {
            // delete when entry.inFlight == 0 && now.Sub(entry.lastSeen) > l.ttl
            !(entry.in_flight == 0 && (now - entry.last_seen).to_std().unwrap_or(Duration::ZERO) > ttl)
        });
    }

/// The limiter of the key, a full one when the key has none yet.
    pub(crate) fn entry_locked<'a>(&self, inner: &'a mut StsLDAPLoginKeyLimiterSetInner, now: Timestamp, key: &str) -> &'a mut StsLDAPLoginKeyLimiter {
        inner.entries.entry(key.to_string()).or_insert_with(|| StsLDAPLoginKeyLimiter { tokens: self.burst as f64, last_refill: now, last_seen: now, in_flight: 0 })
    }

pub(crate) fn refill_locked(&self, now: Timestamp, entry: &mut StsLDAPLoginKeyLimiter) {
        // A clock that went backwards refills nothing.
        let last_refill = if now < entry.last_refill { now } else { entry.last_refill };
        let max_tokens = self.max_tokens_locked(entry);
        if self.refill_every.is_zero() {
            entry.tokens = max_tokens;
        } else {
            let elapsed_nanos = (now - last_refill).num_nanoseconds().unwrap_or(i64::MAX) as f64;
            entry.tokens = (entry.tokens + elapsed_nanos / (self.refill_every.as_nanos() as f64)).min(max_tokens);
        }
        entry.last_refill = now;
    }

/// The most tokens an entry holds: the burst less the reservations in flight (a reservation is only given while a token is left,
    /// so the reservations never outnumber the burst).
    pub(crate) fn max_tokens_locked(&self, entry: &StsLDAPLoginKeyLimiter) -> f64 {
        f64::from(self.burst - entry.in_flight)
    }
}
