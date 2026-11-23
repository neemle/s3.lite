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
use crate::cmd::sts_handlers::sts_ldap_login_reservation::StsLDAPLoginReservation;
use crate::cmd::sts_handlers::sts_ldap_login_key_limiter_set::StsLDAPLoginKeyLimiterSet;

// stsLDAPLoginRateLimiter throttles LDAP STS logins per source IP. It does not
// bucket by username on purpose: a username-keyed bucket is shared across all
// sources, so a single client sending bad-password attempts for a known account
// could keep that account's bucket drained and lock the legitimate user out.
//
// Scope of protection: the per-source bucket caps the attempt rate from any one
// source, and the uniform auth-failure response (not this limiter) is what hides
// whether a username exists. It does not stop attackers who spread across many
// sources (botnets, IPv6 address rotation) or the residual bind-timing side
// channel; those are accepted limitations of an in-memory, per-source control.
pub struct StsLDAPLoginRateLimiter {
    pub(crate) source: Arc<StsLDAPLoginKeyLimiterSet>,
}

impl StsLDAPLoginRateLimiter {
pub fn reserve(&self, source_ip: &str) -> Option<StsLDAPLoginReservation> {
        // An empty source IP means we could not identify the peer; do not throttle
        // rather than collapse every such request into one shared bucket.
        if source_ip == "" {
            return Some(StsLDAPLoginReservation { source: None });
        }

        let source = StsLDAPLoginKeyLimiterSet::reserve(&self.source, utc_now(), source_ip);
        let source = source?;
        Some(StsLDAPLoginReservation { source: Some(source) })
    }
}
