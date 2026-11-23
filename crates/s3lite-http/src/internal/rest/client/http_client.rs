use crate::prelude::Result;
use std::sync::Arc;
use crate::internal::rest::client::HttpRequest;
use crate::internal::rest::client::HttpResponse;
use crate::internal::rest::client::RoundTripper;

/// http.Client
pub(crate) struct HttpClient {
    pub transport: Arc<dyn RoundTripper>,
}

impl HttpClient {
pub async fn execute(&self, request: HttpRequest) -> Result<HttpResponse> {
        self.transport.round_trip(request).await
    }
}
