//! A dialer bound to a network device that does not exist still dials: the binding is best effort, like in the
//! reference.
use s3lite_http::internal::http::{self as x, TCPOptions};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn a_missing_device_does_not_replace_the_error_of_the_dial() {
    let options = TCPOptions { interface: "s3lite-none0".to_string(), ..Default::default() };
    let dial = x::new_internode_dial_context(Duration::from_millis(200), options);
    // TEST-NET-1: nothing answers there
    let error = dial(CancellationToken::new(), "tcp".to_string(), "192.0.2.1:9".to_string()).await.err().unwrap();
    assert!(!error.to_string().contains("s3lite-none0"), "{error}");
}
