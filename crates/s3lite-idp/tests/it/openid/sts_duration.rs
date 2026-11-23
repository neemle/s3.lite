use crate::common::{cfg, clean, client, env_with};
use crate::idp::{Idp, KID, b64, jwk_of};
use s3lite_config::internal::config;
use s3lite_idp::internal::config::identity::openid;
use s3lite_idp::internal::config::identity::openid::{CryptoPublicKey, DUMMY_ROLE_ARN};
use s3lite_kernel::domain::kernel::arn;
use sha1::Digest;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use crate::openid::lookup_are::{claim_cfg, lookup};

#[test]
fn default_expiration_follows_the_requested_seconds() {
    let _e = clean();
    assert_eq!(openid::get_default_expiration("").unwrap(), Duration::from_secs(3600));
    assert_eq!(openid::get_default_expiration("900").unwrap(), Duration::from_secs(900));
    assert_eq!(openid::get_default_expiration("31536000").unwrap(), Duration::from_secs(31_536_000));
    for bad in ["899", "31536001", "abc", "-5", "1.5"] {
        assert!(openid::get_default_expiration(bad).is_err(), "{bad}");
    }
}

#[test]
fn default_expiration_follows_the_sts_duration_variable_when_set() {
    let _e = env_with(&[(config::ENV_SRV_STS_DURATION, "2h")]);
    // with the variable set the server default wins over the request
    assert_eq!(openid::get_default_expiration("900").unwrap(), Duration::from_secs(7200));
    assert_eq!(openid::get_default_expiration("").unwrap(), Duration::from_secs(7200));
}

#[test]
fn a_sts_duration_outside_the_allowed_range_is_invalid() {
    for (variable, valid) in [("1m", false), ("15m", true), ("8760h", true), ("8761h", false)] {
        let _e = env_with(&[(config::ENV_SRV_STS_DURATION, variable)]);
        assert_eq!(openid::get_default_expiration("").is_ok(), valid, "{variable}");
    }
}

#[test]
fn an_unparsable_sts_duration_variable_counts_as_one_hour() {
    let _e = env_with(&[(config::ENV_SRV_STS_DURATION, "soon")]);
    assert_eq!(openid::get_default_expiration("900").unwrap(), Duration::from_secs(3600));
}

#[tokio::test]
async fn claim_providers_have_no_role_arn_and_use_the_subject_as_the_user_id_unless_told_otherwise() {
    let _e = clean();
    let idp = Idp::start();
    let found = lookup(&[&claim_cfg(&idp)], "").await.unwrap();
    assert_eq!(found.provider_cfgs["_"].get_role_arn(), "");
    assert_eq!(found.get_user_id_claim("_"), "sub");
    let list = found.get_config_list(&cfg(&[&claim_cfg(&idp)])).unwrap();
    assert_eq!((list[0].enabled, list[0].role_arn.as_str()), (true, ""));
    // without providers there is nothing to enable, and nothing is reported for an unknown entry
    let mut off = found.duplicate();
    off.enabled = false;
    assert!(!off.provider_enabled());
    let none = openid::Config::default();
    let info = none.get_config_info(&cfg(&[]), "_").unwrap();
    assert!(info.iter().all(|entry| entry.key != "enable"), "{info:?}");
}

#[test]
fn the_openid_sub_system_is_enabled_by_its_config_url() {
    let mut kvs = openid::DEFAULT_KVS.clone();
    assert!(!openid::enabled(&kvs));
    kvs.set("config_url", "https://idp.example.org/.well-known/openid-configuration");
    assert!(openid::enabled(&kvs));
}
