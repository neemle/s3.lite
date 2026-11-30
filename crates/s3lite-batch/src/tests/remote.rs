//! The remote S3 endpoint a replication job talks to: a transport that answers inside the process.
//!
//! A replication job reaches its remote end through an `s3c::Core` built over the transport of the process state
//! (`ReplState::instance_transport`, the very seam `BatchJobReplicateV1::connect` passes to the client). This is that
//! transport: it answers from a table and records every request, so no listener and no port is involved.
#![warn(unused_must_use)]
use std::sync::{Arc, Mutex};
use bytes::Bytes;
use s3lite_kernel::domain::kernel::roundtrip::{RoundTripper, ReqBody, body_reader, empty_body, full_body};
use tokio::io::AsyncReadExt;

/// One answer of the remote endpoint.
#[derive(Clone, Debug)]
pub(crate) struct Reply {
    pub(crate) status: http::StatusCode,
    pub(crate) body: Vec<u8>,
    pub(crate) headers: Vec<(String, String)>,
}

impl Reply {
    /// A 200 with an XML body.
    pub(crate) fn xml(body: &str) -> Reply {
        Reply { status: http::StatusCode::OK, body: body.as_bytes().to_vec(), headers: vec![("Content-Type".to_string(), "application/xml".to_string())] }
    }

    /// A 200 with no body at all.
    pub(crate) fn ok() -> Reply {
        Reply { status: http::StatusCode::OK, body: Vec::new(), headers: Vec::new() }
    }

    /// The S3 error document of `code`, answered with `status`.
    pub(crate) fn error(status: http::StatusCode, code: &str, message: &str) -> Reply {
        let mut reply = Reply::xml(&format!("<Error><Code>{code}</Code><Message>{message}</Message><Resource>/</Resource><RequestId>req-1</RequestId><HostId>host-1</HostId></Error>"));
        reply.status = status;
        reply
    }

    /// The same answer carrying one more header.
    pub(crate) fn with(mut self, name: &str, value: &str) -> Reply {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }
}

/// One request the remote endpoint was given, as the far end sees it.
#[derive(Clone, Debug)]
pub(crate) struct Asked {
    pub(crate) method: String,
    pub(crate) uri: String,
    pub(crate) agent: String,
    pub(crate) authorization: String,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: Vec<u8>,
}

/// The remote endpoint: it answers by method and by a part of the URI, and remembers every request it was given.
pub(crate) struct Remote {
    answers: Mutex<Vec<(String, String, Reply)>>,
    asked: Mutex<Vec<Asked>>,
}

impl Remote {
    pub(crate) fn new() -> Arc<Remote> {
        Arc::new(Remote { answers: Mutex::new(Vec::new()), asked: Mutex::new(Vec::new()) })
    }

    /// The answer for a request whose method is `method` and whose URI contains `uri_part`; the first match wins.
    pub(crate) fn answer(&self, method: &str, uri_part: &str, reply: Reply) {
        self.answers.lock().unwrap().push((method.to_string(), uri_part.to_string(), reply));
    }

    fn pick(&self, method: &str, uri: &str) -> Reply {
        let found = self.answers.lock().unwrap().iter().find(|(asked, part, _)| asked == method && uri.contains(part)).map(|(_, _, reply)| reply.clone());
        found.unwrap_or_else(|| {
            let seen = self.asked.lock().unwrap().len();
            Reply::error(http::StatusCode::NOT_FOUND, "NoSuchKey", &format!("the remote double was asked {seen} request(s) and has no answer for {method} {uri}"))
        })
    }

    /// Forget every answer: the far end of one test says only what that test asks it.
    pub(crate) fn only(&self, method: &str, uri_part: &str, reply: Reply) {
        let mut answers = self.answers.lock().unwrap();
        answers.clear();
        answers.push((method.to_string(), uri_part.to_string(), reply));
    }

    /// The requests this endpoint was given, in order.
    pub(crate) fn requests(&self) -> Vec<Asked> {
        self.asked.lock().unwrap().iter().map(|asked| Asked { method: asked.method.clone(), uri: asked.uri.clone(), agent: asked.agent.clone(), authorization: asked.authorization.clone(), headers: asked.headers.clone(), body: asked.body.clone() }).collect()
    }
}

#[async_trait::async_trait]
impl RoundTripper for Remote {
    async fn round_trip_streaming(&self, request: http::Request<ReqBody>) -> anyhow::Result<http::Response<ReqBody>> {
        let (parts, body) = request.into_parts();
        let uri = parts.uri.to_string();
        let method = parts.method.as_str().to_string();
        let header = |name: &str| parts.headers.get(name).and_then(|value| value.to_str().ok()).unwrap_or_default().to_string();
        let headers = parts.headers.iter().map(|(name, value)| (name.as_str().to_string(), value.to_str().ok().unwrap_or_default().to_string())).collect();
        let mut payload = Vec::new();
        body_reader(body).read_to_end(&mut payload).await.map_err(|error| anyhow::anyhow!("the remote double could not read the body it was sent: {error}"))?;
        self.asked.lock().unwrap().push(Asked { method: method.clone(), uri: uri.clone(), agent: header("User-Agent"), authorization: header("Authorization"), headers, body: payload });
        let reply = self.pick(&method, &uri);
        let mut builder = http::Response::builder().status(reply.status);
        for (name, value) in &reply.headers {
            builder = builder.header(name.as_str(), value.as_str());
        }
        let body = if reply.body.is_empty() { empty_body() } else { full_body(Bytes::from(reply.body)) };
        Ok(builder.body(body).expect("an answer the client can carry"))
    }
}
