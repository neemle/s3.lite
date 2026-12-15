//! The address of an AMQP target: an IPv6 literal is dialled, one that is no AMQP address is refused.
use crate::common::{clean, install_crypto_provider, is_not_connected};
use s3lite_notify::internal::event::target::{self, AMQPArgs};
use std::sync::Arc;

fn check_active(url: &str) -> anyhow::Error {
    let args = AMQPArgs { enable: true, url: url.to_string(), exchange_type: "direct".to_string(), ..Default::default() };
    let target = target::new_amqp_target("address", args, Arc::new(|_ctx, _err, _id, _kind| {})).unwrap();
    target.check_active().unwrap_err()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_ipv6_address_is_dialled_and_a_broken_address_is_named() {
    let _e = clean();
    install_crypto_provider();
    let error = check_active("amqp://[::1]:1/");
    assert!(is_not_connected(&error), "{error}");
    for url in ["not a url", "http://broker.test/"] {
        let error = check_active(url).to_string();
        assert!(error.starts_with("invalid AMQP endpoint: "), "{url}: {error}");
    }
}
