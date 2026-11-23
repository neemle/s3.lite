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
use crate::rest_client::seen::Seen;
use crate::rest_client::answer::Answer;

pub(super) struct Fake {
    pub(super) seen: parking_lot::Mutex<Vec<Seen>>,
    pub(super) answer: Answer,
}

#[async_trait::async_trait]
impl RoundTripper for Fake {
    async fn round_trip(&self, mut request: HttpRequest) -> Result<HttpResponse> {
        let mut body = Vec::new();
        if let Some(test_body) = request.body.as_mut() {
            test_body.read_to_end(&mut body)?;
        }
        let hdr = |k: &str| request.header.get(k).map(|value| value.to_str().unwrap().to_string());
        let n = {
            let mut seen = self.seen.lock();
            seen.push(Seen {
                method: request.method.clone(),
                url: request.url.to_string(),
                auth: hdr("Authorization"),
                stamp: hdr("X-Minio-Time"),
                body,
                content_length: request.content_length,
            });
            seen.len()
        };
        let (code, data) = (self.answer)(n)?;
        Ok(HttpResponse {
            status: format!("{code} status"),
            status_code: code,
            header: http::HeaderMap::new(),
            body: Box::new(rest::NopCloser(Cursor::new(data))),
        })
    }
}
