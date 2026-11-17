//! A hyper-level front service: the service that answers every request no surface claimed. The S3 listener installs the
//! `s3s` service of `s3lite-s3-api` here (the S3 protocol owns the whole path space that the surfaces leave); a listener
//! without a front service answers with the fallback.
//!
//! A request it serves carries a [`ConnMeta`](super::ConnMeta) extension: the peer address, the TLS state of the connection
//! and the request context.
use futures::future::BoxFuture;

/// The response body of a front service.
pub type FrontBody = http_body_util::combinators::UnsyncBoxBody<bytes::Bytes, std::io::Error>;

/// A service that answers the requests of a listener that no surface claims.
pub trait FrontService: Send + Sync {
    /// Answers a request.
    fn serve(&self, req: hyper::Request<hyper::body::Incoming>) -> BoxFuture<'static, hyper::Response<FrontBody>>;
}
