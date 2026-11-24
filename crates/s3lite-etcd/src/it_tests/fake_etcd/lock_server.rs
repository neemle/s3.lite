use futures::future::BoxFuture;
use std::task::{Context, Poll};
use crate::it_tests::fake_etcd::services::Services;
use crate::it_tests::fake_etcd::lock_request::LockRequest;
use crate::it_tests::fake_etcd::lock_response::LockResponse;
use crate::it_tests::fake_etcd::lock_method::LockMethod;

/// The `Lock` method of `v3lockpb.Lock`, served by hand because the client crate does not export the generated server.
#[derive(Clone)]
pub(super) struct LockServer(pub(super) Services);

impl tonic::server::NamedService for LockServer {
    const NAME: &'static str = "v3lockpb.Lock";
}

impl tower::Service<http::Request<tonic::body::Body>> for LockServer {
    type Response = http::Response<tonic::body::Body>;
    type Error = std::convert::Infallible;
    type Future = BoxFuture<'static, Result<Self::Response, Self::Error>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, request: http::Request<tonic::body::Body>) -> Self::Future {
        let shared = self.0 .0.clone();
        Box::pin(async move {
            let mut grpc = tonic::server::Grpc::new(tonic_prost::ProstCodec::<LockResponse, LockRequest>::default());
            Ok(grpc.unary(LockMethod(shared), request).await)
        })
    }
}
