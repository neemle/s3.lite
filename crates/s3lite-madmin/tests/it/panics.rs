//! Panic paths: a credential provider that panics must not poison the client; the panic surfaces to the caller (or the
//! join handle of a spawned task) and the next call works.
use crate::fake::{Fake, Resp};
use s3lite_madmin::client::{New, NewWithOptions, Options};
use s3lite_s3client::credentials::{self, Provider, Value};
use s3lite_testkit::{catch_panic, panic_message};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Arc;

struct Flaky {
    calls: Arc<AtomicI32>,
}

impl Provider for Flaky {
    fn Retrieve(&self) -> anyhow::Result<Value> {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            panic!("provider exploded");
        }
        Ok(Value { AccessKeyID: "AK".into(), SecretAccessKey: "SK".into(), SessionToken: String::new(), SignerType: credentials::SignatureV4 })
    }

    fn IsExpired(&self) -> bool {
        false
    }
}

fn flaky_client(host: &str) -> (s3lite_madmin::AdminClient, Arc<AtomicI32>) {
    let calls = Arc::new(AtomicI32::new(0));
    let opts = Options { Creds: credentials::New(Box::new(Flaky { calls: calls.clone() })), ..Default::default() };
    (NewWithOptions(host, opts).unwrap(), calls)
}

#[tokio::test]
async fn a_panicking_provider_in_a_spawned_call_is_a_join_error_and_the_client_survives() {
    let f = Fake::start(|_| Resp::json("{}")).await;
    let (c, calls) = flaky_client(&f.host());
    let c2 = c.clone();
    let joined = tokio::spawn(async move { c2.ServerInfo().await }).await;
    let err = joined.expect_err("the task must have panicked");
    assert!(err.is_panic());
    assert_eq!(panic_message(&*err.into_panic()), "provider exploded");
    assert!(f.requests().is_empty());
    c.ServerInfo().await.expect("the second call goes through");
    assert_eq!(f.requests().len(), 1);
    assert!(calls.load(Ordering::SeqCst) >= 2);
}

#[test]
fn a_panicking_provider_is_caught_by_the_caller_and_leaves_the_client_usable() {
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let f = rt.block_on(Fake::start(|_| Resp::json("{}")));
    let (c, _) = flaky_client(&f.host());
    let r = catch_panic(|| rt.block_on(c.ServerInfo()));
    assert_eq!(r.unwrap_err(), "provider exploded");
    assert!(rt.block_on(c.ServerInfo()).is_ok());
}

#[tokio::test]
async fn a_panicking_handler_of_the_peer_endpoint_is_a_transport_error_not_a_panic() {
    let f = Fake::start(|_| panic!("handler exploded")).await;
    let c = New(&f.host(), "AK", "SK", false).unwrap();
    assert!(c.ServerInfo().await.is_err());
}
