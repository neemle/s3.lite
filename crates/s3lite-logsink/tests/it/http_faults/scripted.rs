use s3lite_kernel::domain::kernel::net as xnet;
use crate::common::{clean, ctx, wait_for};
use anyhow::Result;
use async_trait::async_trait;
use bytes::Bytes;
use parking_lot::Mutex;
use s3lite_kernel::domain::kernel::roundtrip::{HttpRequest, HttpResponse, ReqBody, RoundTripper};
use s3lite_logsink::internal::logger::target::http;
use s3lite_logsink::internal::logger::LogSink;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use crate::http_faults::answer::Answer;

/// A transport that answers from a script (200 when the script is used up) and keeps the requests it got.
pub(super) struct Scripted {
    pub(super) script: Mutex<VecDeque<Answer>>,
    pub(super) requests: Mutex<Vec<HttpRequest>>,
}

impl Scripted {
pub(super) fn new(script: Vec<Answer>) -> Arc<Scripted> {
        Arc::new(Scripted { script: Mutex::new(script.into()), requests: Mutex::new(Vec::new()) })
    }

pub(super) fn bodies(&self) -> Vec<String> {
        self.requests.lock().iter().map(|request| String::from_utf8_lossy(request.body()).to_string()).collect()
    }
}

#[async_trait]
impl RoundTripper for Scripted {
    async fn round_trip_streaming(&self, _req: ::http::Request<ReqBody>) -> Result<::http::Response<ReqBody>> {
        Err(anyhow::anyhow!("the sink sends buffered requests"))
    }

    async fn round_trip(&self, req: HttpRequest) -> Result<HttpResponse> {
        self.requests.lock().push(req);
        let answer = self.script.lock().pop_front().unwrap_or(Answer::Status(200));
        match answer {
            Answer::Status(code) => Ok(::http::Response::builder().status(code).body(Bytes::new()).unwrap()),
            Answer::Fail(text) => Err(anyhow::anyhow!(text)),
            Answer::Slow(delay) => {
                tokio::time::sleep(delay).await;
                Ok(::http::Response::builder().status(200).body(Bytes::new()).unwrap())
            }
            Answer::Hang => std::future::pending().await,
        }
    }
}
