use crate::internal::http::server::surface;
use crate::internal::http::server::req_guard::ReqGuard;
use crate::internal::http::server::resp_body::RespBody;

// guardedBody - the response body; completing (or dropping) it ends the request for ConnState purposes.
pub(super) struct GuardedBody {
    pub(super) inner: RespBody,
    pub(super) _guard: ReqGuard,
    pub(super) _end: Option<surface::ReqEnd>,
}

impl hyper::body::Body for GuardedBody {
    type Data = bytes::Bytes;
    type Error = std::io::Error;
    fn poll_frame(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<Option<std::result::Result<hyper::body::Frame<bytes::Bytes>, std::io::Error>>> {
        std::pin::Pin::new(&mut self.inner).poll_frame(cx)
    }
    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }
    fn size_hint(&self) -> hyper::body::SizeHint {
        self.inner.size_hint()
    }
}
