//! A hyper-level front service: a request it claims is answered before the net/http shim (`serve_one`) sees it.
//! W11 spike: the S3 surface served by the `s3s` crate sits here while the rest of the routes stay on the old handler.
use futures::future::BoxFuture;

/// The response body of a front service (what the shim body type is made of).
pub type FrontBody = http_body_util::combinators::UnsyncBoxBody<bytes::Bytes, std::io::Error>;

/// A service that takes over a subset of the requests of one listener.
pub trait FrontService: Send + Sync {
    /// Is this request answered by the front service? Called once per request, before the body is touched.
    fn claims(&self, req: &hyper::Request<hyper::body::Incoming>) -> bool;
    /// Answers a claimed request.
    fn serve(&self, req: hyper::Request<hyper::body::Incoming>) -> BoxFuture<'static, hyper::Response<FrontBody>>;
}

/// The peer address of the connection a request arrived on ("ip:port"); `serve_one` puts it into the request
/// extensions of a claimed request.
#[derive(Clone, Debug)]
pub struct RemoteAddr(pub String);
