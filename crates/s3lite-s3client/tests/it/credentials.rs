//! `pkg::credentials`: caching `Credentials`, static / env / chain providers and the network
//! providers (STS flavours, IAM) against the scripted endpoint.
use s3lite_s3client::credentials::*;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Arc;

struct Counting {
    calls: Arc<AtomicI32>,
    expired: Arc<AtomicI32>,
    fail_from: i32,
}

impl Provider for Counting {
    fn retrieve(&self) -> anyhow::Result<Value> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        if self.fail_from > 0 && n >= self.fail_from {
            return Err(anyhow::anyhow!("retrieve failed on call {n}"));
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
    let c = new(Box::new(Counting { calls: calls.clone(), expired: expired.clone(), fail_from: 3 }));
    assert!(c.is_expired(), "never retrieved");
    assert_eq!(c.get_value().unwrap().access_key_id, "AK1");
    assert_eq!(c.get_value().unwrap().access_key_id, "AK1");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    expired.store(1, Ordering::SeqCst);
    assert!(c.is_expired());
    assert_eq!(c.get_value().unwrap().access_key_id, "AK2");
    let error = c.get_value().unwrap_err();
    assert_eq!(error.to_string(), "retrieve failed on call 3");
}

