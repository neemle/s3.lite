//! `Credentials`: the cache of a provider, expiry, forced refresh, panicking providers.
use crate::credentials::{new, new_static_v4, Credentials, Provider, Value};
use anyhow::anyhow;
use crate::prelude::Result;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_testkit::catch_panic;
use std::sync::atomic::{AtomicI32, Ordering};

struct Counting {
    calls: Arc<AtomicI32>,
    expired: Arc<AtomicI32>,
    fail_from: i32,
}

impl Provider for Counting {
    fn retrieve(&self) -> Result<Value> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        if self.fail_from > 0 && n >= self.fail_from {
            return Err(anyhow!("retrieve failed on call {n}"));
        }
        Ok(Value { access_key_id: format!("AK{n}"), secret_access_key: "SK".into(), ..Default::default() })
    }

    fn is_expired(&self) -> bool {
        self.expired.load(Ordering::SeqCst) > 0
    }
}

#[test]
fn provider_is_retrieved_again_only_after_expiry_and_errors_surface() {
    let (calls, expired) = (Arc::new(AtomicI32::new(0)), Arc::new(AtomicI32::new(0)));
    let credentials = new(Box::new(Counting { calls: calls.clone(), expired: expired.clone(), fail_from: 3 }));
    assert_eq!(credentials.get_value().unwrap().access_key_id, "AK1");
    assert_eq!(credentials.get_value().unwrap().access_key_id, "AK1");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    expired.store(1, Ordering::SeqCst);
    assert_eq!(credentials.get_value().unwrap().access_key_id, "AK2");
    assert_eq!(credentials.get_value().unwrap_err().to_string(), "retrieve failed on call 3");
}

#[test]
fn expire_forces_a_new_retrieval() {
    let (calls, expired) = (Arc::new(AtomicI32::new(0)), Arc::new(AtomicI32::new(0)));
    let credentials = new(Box::new(Counting { calls: calls.clone(), expired, fail_from: 0 }));
    assert_eq!(credentials.get_value().unwrap().access_key_id, "AK1");
    credentials.expire();
    assert_eq!(credentials.get_value().unwrap().access_key_id, "AK2");
    assert_eq!(credentials.get_value().unwrap().access_key_id, "AK2");
    // credentials without a provider are anonymous and have nothing to expire
    Credentials::default().expire();
    assert_eq!(Credentials::default().get_value().unwrap(), Value::default());
    assert_eq!(format!("{:?}", credentials), "Credentials{..}");
}

#[test]
fn static_credentials_never_expire() {
    let credentials = new_static_v4("AK", "SK", "TOKEN");
    let value = credentials.get_value().unwrap();
    assert_eq!((value.access_key_id.as_str(), value.secret_access_key.as_str(), value.session_token.as_str()), ("AK", "SK", "TOKEN"));
    credentials.expire();
    assert_eq!(credentials.get_value().unwrap(), value);
}

struct Flaky {
    calls: AtomicI32,
}

impl Provider for Flaky {
    fn retrieve(&self) -> Result<Value> {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            panic!("provider exploded");
        }
        Ok(Value { access_key_id: "AK".into(), secret_access_key: "SK".into(), session_token: String::new() })
    }

    fn is_expired(&self) -> bool {
        false
    }
}

#[test]
fn a_panicking_provider_leaves_the_credentials_usable() {
    let credentials = new(Box::new(Flaky { calls: AtomicI32::new(0) }));
    let result = catch_panic(|| credentials.get_value());
    assert_eq!(result.unwrap_err(), "provider exploded");
    // the cache locks were released by the unwinding: the next call retrieves again and succeeds
    assert_eq!(credentials.get_value().unwrap().access_key_id, "AK");
    assert_eq!(credentials.get_value().unwrap().access_key_id, "AK");
}
