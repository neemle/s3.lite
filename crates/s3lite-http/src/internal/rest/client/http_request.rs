use crate::prelude::Result;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;
use crate::internal::ioutil::IoReadCloser;

/// http.Request
pub struct HttpRequest {
    pub method: String,
    pub url: url::Url,
    pub proto: String,
    pub proto_major: i32,
    pub proto_minor: i32,
    pub header: http::HeaderMap,
    pub body: Option<Box<dyn IoReadCloser + Send>>,
    pub get_body: Option<Arc<dyn Fn() -> Result<Box<dyn IoReadCloser + Send>> + Send + Sync>>,
    pub content_length: i64,
    pub host: String,
    pub ctx: CancellationToken,
    pub deadline: Option<std::time::Instant>,
}

impl HttpRequest {
pub fn context(&self) -> &CancellationToken {
        &self.ctx
    }
}
