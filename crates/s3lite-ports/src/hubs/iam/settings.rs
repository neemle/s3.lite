//! Read access to what the IAM system knows about its identity providers and about its own refresh loop.
#![warn(unused_must_use)]
use parking_lot::RwLock;
use s3lite_idp::internal::config::identity::{ldap, openid, tls};

/// The identity provider configurations the IAM system applied (locks: the configuration is replaced on reload).
pub trait IdentityProviderSettings: Send + Sync {
    /// The LDAP provider (only meaningful when the users system is LDAP).
    fn ldap_config(&self) -> &RwLock<ldap::Config>;
    /// The OpenID providers.
    fn open_id_config(&self) -> &RwLock<openid::Config>;
    /// The STS TLS provider.
    fn sts_tls_config(&self) -> &RwLock<tls::Config>;
}

/// The revocation records of the identity store (metrics): none until the store is loaded.
pub trait IamRevocationRecords: Send + Sync {
    fn revocation_record_count(&self) -> Option<usize>;
}

/// The counters of the periodic refresh (metrics).
pub trait IamRefreshStatistics: Send + Sync {
    fn last_refresh_time_unix_nano(&self) -> u64;
    fn last_refresh_duration_milliseconds(&self) -> u64;
    fn total_refresh_successes(&self) -> u64;
    fn total_refresh_failures(&self) -> u64;
}
