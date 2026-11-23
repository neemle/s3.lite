use std::sync::Arc;
use futures::future::BoxFuture;
use crate::internal::grid::manager::HttpRequest;
use crate::internal::grid::manager::HttpResponse;

// http.HandlerFunc
pub type HttpHandlerFunc = Arc<dyn Fn(HttpRequest) -> BoxFuture<'static, HttpResponse> + Send + Sync>;
