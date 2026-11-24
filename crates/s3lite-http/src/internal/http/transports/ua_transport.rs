use crate::prelude::Result;
use std::sync::Arc;
use async_trait::async_trait;
use s3lite_kernel::domain::kernel::roundtrip::{
    HttpRequest, HttpResponse, ReqBody, RoundTripper,
};

// uaTransport - User-Agent  transport
pub(crate) struct UaTransport {
    pub ua: String,
    pub rt: Arc<dyn RoundTripper>,
}

#[async_trait]
impl RoundTripper for UaTransport {
    async fn round_trip(&self, request: HttpRequest) -> Result<HttpResponse> {
        let mut req2 = request.clone();
        req2.headers_mut().insert(http::header::USER_AGENT, http::HeaderValue::from_str(&self.ua)?);
        self.rt.round_trip(req2).await
    }

    async fn round_trip_stream(&self, mut req: http::Request<ReqBody>) -> Result<HttpResponse> {
        req.headers_mut().insert(http::header::USER_AGENT, http::HeaderValue::from_str(&self.ua)?);
        self.rt.round_trip_stream(req).await
    }

    async fn round_trip_streaming(&self, mut req: http::Request<ReqBody>) -> Result<http::Response<ReqBody>> {
        req.headers_mut().insert(http::header::USER_AGENT, http::HeaderValue::from_str(&self.ua)?);
        self.rt.round_trip_streaming(req).await
    }
}

#[cfg(test)]
mod tests;
