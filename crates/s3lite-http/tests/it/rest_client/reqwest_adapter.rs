use crate::common::{app, header_of, reply, serve};
use anyhow::{Result, anyhow};
use s3lite_http::internal::rest;
use s3lite_http::internal::rest::{HttpRequest, HttpResponse, RequestBody, RestCall, RoundTripper};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;
use crate::rest_client::client_error::no_values;

#[tokio::test]
async fn the_reqwest_adapter_reports_a_dead_peer_as_a_network_error() {
    let dead = {
        let tcp_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        tcp_listener.local_addr().unwrap()
    };
    let tr: Arc<dyn RoundTripper> = Arc::new(reqwest::Client::new());
    let dir = Arc::new(rest::new_client(&url::Url::parse(&format!("http://{dead}")).unwrap(), tr, None));
    let error = dir.call(&CancellationToken::new(), RestCall::new("x", &no_values())).await.err().unwrap();
    assert!(error.downcast_ref::<rest::NetworkError>().is_some(), "{error:#}");
}
