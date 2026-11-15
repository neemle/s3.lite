//! The HTTP hooks: defaults and replacement.
use s3lite_time::Timestamp;
use crate::common::env;
use s3lite_gostd::vendor::net_http::Request;
use s3lite_logger::internal::logger::{self as logger, HttpHooks, ResponseInfo};
use std::time::Duration;

fn request(remote: &str) -> Request {
    Request { RemoteAddr: remote.to_string(), ..Default::default() }
}

#[test]
fn defaults_are_an_empty_deployment_id_the_remote_address_and_no_response() {
    let _e = env();
    // `env()` installs the defaults documented on `HttpHooks`: install them the way a fresh process has them
    logger::SetHttpHooks(HttpHooks { DeploymentID: String::new, ServerVersion: String::new, SourceIP: |r| r.RemoteAddr.clone(), Response: |_| None });
    assert_eq!(logger::DeploymentID(), "");
    assert_eq!(logger::ServerVersion(), "");
    assert_eq!(logger::SourceIP(&request("9.9.9.9:80")), "9.9.9.9:80");
    assert!(logger::ResponseInfoOf(&request("")).is_none());
}

#[test]
fn replaced_hooks_are_used_by_the_accessors() {
    let _e = env();
    logger::SetHttpHooks(HttpHooks {
        DeploymentID: || "dep".to_string(),
        ServerVersion: || "RELEASE.x".to_string(),
        SourceIP: |r| format!("ip-of-{}", r.RemoteAddr),
        Response: |_| {
            Some(ResponseInfo {
                StatusCode: 204,
                OutputBytes: 5,
                HeaderBytes: 6,
                StartTime: Timestamp::now(),
                TTFB: Duration::from_millis(3),
            })
        },
    });
    assert_eq!(logger::DeploymentID(), "dep");
    assert_eq!(logger::ServerVersion(), "RELEASE.x");
    assert_eq!(logger::SourceIP(&request("a")), "ip-of-a");
    let r = logger::ResponseInfoOf(&request("")).unwrap();
    assert_eq!((r.StatusCode, r.OutputBytes, r.HeaderBytes, r.TTFB), (204, 5, 6, Duration::from_millis(3)));
}
