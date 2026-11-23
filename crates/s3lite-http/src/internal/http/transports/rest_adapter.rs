use bytes::Bytes;
use crate::prelude::Result;
use std::sync::Arc;
use async_trait::async_trait;
use s3lite_kernel::domain::kernel::roundtrip::RoundTripper;
use crate::internal::http::transports::user_host::reader_body;

// ---- adapter between the RoundTripper traits (internal::http, rest::client) ----

// restAdapter lets an internal::http RoundTripper (globalInternodeTransport) be used by rest::NewClient.
pub struct RestAdapter(pub Arc<dyn RoundTripper>);

#[async_trait]
impl crate::internal::rest::RoundTripper for RestAdapter {
    async fn round_trip(&self, mut req: crate::internal::rest::HttpRequest) -> Result<crate::internal::rest::HttpResponse> {
        use std::io::Read;
        let mut builder = http::Request::builder().method(req.method.as_str()).uri(req.url.to_string());
        if let Some(headers) = builder.headers_mut() {
            *headers = req.header.clone();
        }
        // A reader of unknown length (no GetBody, no ContentLength: the netperf reader) is streamed.
        let streamed = req.body.is_some() && req.get_body.is_none() && req.content_length <= 0;
        let response = if streamed {
            self.0.round_trip_stream(builder.body(reader_body(req.body.take().unwrap()))?).await?
        } else {
            let mut data = Vec::new();
            if let Some(mut body) = req.body.take() {
                body.read_to_end(&mut data)?;
            }
            self.0.round_trip(builder.body(Bytes::from(data))?).await?
        };
        let (parts, data) = response.into_parts();
        Ok(crate::internal::rest::HttpResponse {
            status: parts.status.to_string(),
            status_code: parts.status.as_u16(),
            header: parts.headers,
            body: Box::new(crate::internal::rest::NopCloser(std::io::Cursor::new(data))),
        })
    }
}
