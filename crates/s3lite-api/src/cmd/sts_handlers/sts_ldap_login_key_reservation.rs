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
use crate::cmd::sts_handlers::sts_ldap_login_key_limiter_set::StsLDAPLoginKeyLimiterSet;

pub(crate) struct StsLDAPLoginKeyReservation {
    pub set: Arc<StsLDAPLoginKeyLimiterSet>,
    pub entry: String, // key of the *stsLDAPLoginKeyLimiter in set.entries
    pub finalized: bool,
}

impl StsLDAPLoginKeyReservation {
pub(crate) fn commit_at(&mut self, now: Timestamp) {
        self.finalize(now, false);
    }

pub(crate) fn cancel_at(&mut self, now: Timestamp) {
        self.finalize(now, true);
    }

pub(crate) fn finalize(&mut self, now: Timestamp, refund: bool) {
        // r == nil is unrepresentable here

        let mut inner = self.set.mu.lock();

        if self.finalized {
            return;
        }

        // The cleanup keeps every entry with a reservation in flight.
        let entry = inner.entries.get_mut(&self.entry).expect("an entry with a reservation in flight is never cleaned up");
        self.set.refill_locked(now, entry);
        entry.last_seen = now;
        entry.in_flight -= 1;
        if refund {
            entry.tokens = (entry.tokens + 1.0).min(self.set.max_tokens_locked(entry));
        }

        self.finalized = true;
    }
}
