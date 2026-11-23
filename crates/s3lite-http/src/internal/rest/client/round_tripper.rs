use crate::prelude::Result;
use crate::internal::rest::client::HttpRequest;
use crate::internal::rest::client::HttpResponse;

/// http.RoundTripper
#[async_trait::async_trait]
pub trait RoundTripper: Send + Sync {
    async fn round_trip(&self, request: HttpRequest) -> Result<HttpResponse>;
}
