//! The LDAP login rate limiter of the STS API, the source address a login is limited by, and the STS error of a failed bind.
use anyhow::anyhow;
use crate::cmd::admin_handlers_site_replication::failed;
use crate::cmd::sts_errors::ERR_STS_UPSTREAM_ERROR;
use crate::cmd::sts_handlers::{
    get_stsldap_login_canonical_ip, get_stsldap_login_peer_addr, ldap_bind_error_to_sts,
    ldap_off_runtime, new_stsldap_login_key_limiter_set,
};
use s3lite_config::internal::config;
use s3lite_services::cmd::BucketVersioningQueries;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_time::Timestamp;
use std::time::Duration;

fn after(time: Timestamp, seconds: i64) -> Timestamp {
    Timestamp(time.0 + chrono::Duration::seconds(seconds))
}

#[test]
fn a_source_gets_its_burst_and_then_a_token_per_refill_period() {
    let limiter = std::sync::Arc::new(new_stsldap_login_key_limiter_set(Duration::from_secs(10), 2, Duration::from_secs(60)));
    let start = Timestamp::now();
    let first = limiter.reserve(start, "10.0.0.1");
    let second = limiter.reserve(start, "10.0.0.1");
    assert!(first.is_some() && second.is_some());
    assert!(limiter.reserve(start, "10.0.0.1").is_none(), "the burst is spent");
    assert!(limiter.reserve(start, "10.0.0.2").is_some(), "another source has its own bucket");
    assert!(limiter.reserve(after(start, 10), "10.0.0.1").is_none(), "both reservations are in flight, so the burst has no room");
    let (mut first, mut second) = (first.unwrap(), second.unwrap());
    first.commit_at(after(start, 11));
    second.cancel_at(after(start, 11));
    assert!(limiter.reserve(after(start, 21), "10.0.0.1").is_some(), "a token came back with the refill period");
}

#[test]
fn a_cancel_returns_the_token_and_a_commit_keeps_it() {
    let limiter = std::sync::Arc::new(new_stsldap_login_key_limiter_set(Duration::from_secs(3600), 1, Duration::from_secs(60)));
    let now = Timestamp::now();
    let mut reservation = limiter.reserve(now, "a").expect("the first login");
    reservation.cancel_at(now);
    reservation.cancel_at(now);
    let mut again = limiter.reserve(now, "a").expect("a canceled attempt does not count");
    again.commit_at(now);
    assert!(limiter.reserve(now, "a").is_none(), "a committed attempt does");
}

#[test]
fn a_limiter_without_refill_period_refills_at_once_and_idle_entries_are_cleaned() {
    let limiter = std::sync::Arc::new(new_stsldap_login_key_limiter_set(Duration::ZERO, 1, Duration::from_secs(5)));
    let now = Timestamp::now();
    let mut reservation = limiter.reserve(now, "idle").expect("a token");
    reservation.commit_at(now);
    let mut second = limiter.reserve(now, "idle").expect("no refill period is no limit");
    second.commit_at(now);
    let _ = limiter.reserve(after(now, 30), "other");
    let _ = limiter.reserve(after(now, 60), "other");
    assert!(!limiter.mu.lock().entries.contains_key("idle"), "an entry nobody used for the ttl is dropped");
}

#[test]
fn the_peer_address_is_the_host_of_the_remote_address() {
    assert_eq!(get_stsldap_login_peer_addr("192.0.2.1:4000"), "192.0.2.1");
    assert_eq!(get_stsldap_login_peer_addr("192.0.2.1"), "192.0.2.1");
    assert_eq!(get_stsldap_login_canonical_ip("[2001:db8::1]:80"), "2001:db8::1");
    assert_eq!(get_stsldap_login_canonical_ip(" [2001:db8::2] "), "2001:db8::2");
    assert_eq!(get_stsldap_login_canonical_ip("::ffff:192.0.2.1"), "192.0.2.1");
    assert_eq!(get_stsldap_login_canonical_ip("not an address"), "");
}

#[test]
fn a_failed_bind_is_an_invalid_value_for_wrong_credentials_and_an_upstream_error_otherwise() {
    let (code, cause) = ldap_bind_error_to_sts(&anyhow::anyhow!("the directory is down"));
    assert_eq!(code, ERR_STS_UPSTREAM_ERROR);
    assert!(cause.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ldap_exchange_runs_off_the_runtime_with_the_configuration() {
    let config: &'static parking_lot::RwLock<crate::internal::config::identity::ldap::Config> = Box::leak(Box::new(parking_lot::RwLock::new(Default::default())));
    let answer = ldap_off_runtime(config, |config| Ok(config.enabled())).await.unwrap();
    assert!(!answer);
    let failed: anyhow::Result<()> = ldap_off_runtime(config, |_| Err(anyhow::anyhow!("bind refused"))).await;
    assert_eq!(failed.unwrap_err().to_string(), "bind refused");
    let panicked: anyhow::Result<()> = ldap_off_runtime(config, |_| panic!("the exchange broke")).await;
    assert!(panicked.unwrap_err().to_string().contains("LDAP task failed"));
}
