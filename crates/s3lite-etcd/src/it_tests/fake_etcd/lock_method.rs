use futures::future::BoxFuture;
use std::sync::Arc;
use tonic::{Request, Response, Status};
use crate::it_tests::fake_etcd::shared::Shared;
use crate::it_tests::fake_etcd::free_lock::lock_when_free;
use crate::it_tests::fake_etcd::lock_request::LockRequest;
use crate::it_tests::fake_etcd::lock_response::LockResponse;

pub(super) struct LockMethod(pub(super) Arc<Shared>);

impl tonic::server::UnaryService<LockRequest> for LockMethod {
    type Response = LockResponse;
    type Future = BoxFuture<'static, Result<Response<LockResponse>, Status>>;

    fn call(&mut self, request: Request<LockRequest>) -> Self::Future {
        let shared = self.0.clone();
        let LockRequest { name, lease } = request.into_inner();
        Box::pin(lock_when_free(shared, name, lease))
    }
}
