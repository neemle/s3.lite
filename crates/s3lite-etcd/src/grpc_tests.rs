use super::*;
use etcd_client::proto::{
    PbDeleteRequest, PbDeleteResponse, PbKeyValue, PbLeaseGrantRequest, PbLeaseGrantResponse, PbLeaseRevokeRequest,
    PbLeaseRevokeResponse, PbPutRequest, PbPutResponse, PbRangeRequest, PbRangeResponse, PbStatusRequest,
    PbStatusResponse,
};
use etcd_client::{BalancedChannelBuilder, Channel};
use std::future::{Ready, ready};
use tonic::Status;
use tonic::body::Body;
use tonic::server::{Grpc, UnaryService};
use tonic::transport::{Endpoint, channel::Change};
use tower::util::BoxCloneSyncService;

#[path = "grpc_tests/grpc_calls_and_tls.rs"]
mod grpc_calls_and_tls;

#[path = "grpc_stream_tests.rs"]
mod stream_tests;

type Request = http::Request<Body>;
type Response = http::Response<Body>;
type Updates = tokio::sync::mpsc::Sender<Change<http::Uri, Endpoint>>;

struct LocalChannel<F>(F);

impl<F, Fut> BalancedChannelBuilder for LocalChannel<F>
where
    F: Fn(Request) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Result<Response, tower::BoxError>> + Send + 'static,
{
    type Error = tonic::transport::Error;

    fn balanced_channel(self, capacity: usize) -> Result<(Channel, Updates), Self::Error> {
        let (send, mut receive) = tokio::sync::mpsc::channel(capacity);
        tokio::spawn(async move { while receive.recv().await.is_some() {} });
        let service = BoxCloneSyncService::new(tower::service_fn(self.0));
        Ok((Channel::Custom(service), send))
    }
}

async fn dial<F, Fut>(config: &EtcdConfig, handler: F) -> Result<Client, etcd_client::Error>
where
    F: Fn(Request) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Result<Response, tower::BoxError>> + Send + 'static,
{
    Client::connect_with_balanced_channel(&config.endpoints, None, LocalChannel(handler)).await
}

fn config() -> EtcdConfig {
    EtcdConfig {
        endpoints: vec!["http://etcd.example:2379".into()],
        ..Default::default()
    }
}

struct Call<F>(F);

impl<F, Input, Output> UnaryService<Input> for Call<F>
where
    F: FnMut(Input) -> Result<Output, Status>,
{
    type Response = Output;
    type Future = Ready<Result<tonic::Response<Output>, Status>>;

    fn call(&mut self, request: tonic::Request<Input>) -> Self::Future {
        ready((self.0)(request.into_inner()).map(tonic::Response::new))
    }
}

async fn unary<Input, Output>(request: Request, handler: impl FnMut(Input) -> Result<Output, Status>) -> Response
where
    Input: prost::Message + Default + Send + 'static,
    Output: prost::Message + Send + 'static,
{
    Grpc::new(tonic_prost::ProstCodec::default())
        .unary(Call(handler), request)
        .await
}

#[derive(Clone, PartialEq, prost::Message)]
struct LockArgs {
    #[prost(bytes, tag = "1")]
    name: Vec<u8>,
    #[prost(int64, tag = "2")]
    lease: i64,
}

#[derive(Clone, PartialEq, prost::Message)]
struct LockedKey {
    #[prost(bytes, tag = "2")]
    key: Vec<u8>,
}

async fn key_rpcs(request: Request) -> Result<Response, tower::BoxError> {
    let response = match request.uri().path() {
        "/etcdserverpb.Maintenance/Status" => {
            unary(request, |_: PbStatusRequest| Ok(PbStatusResponse::default())).await
        }
        "/etcdserverpb.KV/Range" => unary(request, range).await,
        "/etcdserverpb.KV/Put" => unary(request, put).await,
        "/etcdserverpb.KV/DeleteRange" => unary(request, delete).await,
        "/etcdserverpb.Lease/LeaseGrant" => unary(request, grant).await,
        "/etcdserverpb.Lease/LeaseRevoke" => {
            unary(request, |revoke: PbLeaseRevokeRequest| {
                assert_eq!(revoke.id, 17);
                Ok(PbLeaseRevokeResponse::default())
            })
            .await
        }
        "/v3lockpb.Lock/Lock" => unary(request, lock).await,
        unexpected => panic!("unexpected RPC {unexpected}"),
    };
    Ok(response)
}

fn put(request: PbPutRequest) -> Result<PbPutResponse, Status> {
    assert_eq!(request.key, b"archive/catalog");
    assert_eq!(request.value, b"ready");
    assert!(matches!(request.lease, 0 | 17));
    Ok(PbPutResponse::default())
}

fn delete(request: PbDeleteRequest) -> Result<PbDeleteResponse, Status> {
    assert_eq!(request.key, b"archive/catalog");
    assert!(request.range_end.is_empty() || request.range_end == b"archive/cataloh");
    Ok(PbDeleteResponse::default())
}

fn lock(request: LockArgs) -> Result<LockedKey, Status> {
    assert_eq!(
        (request.name.as_slice(), request.lease),
        (b"archive/lock".as_slice(), 17)
    );
    Ok(LockedKey {
        key: b"archive/lock/17".to_vec(),
    })
}

fn range(request: PbRangeRequest) -> Result<PbRangeResponse, Status> {
    assert_eq!(request.key, b"archive/catalog");
    if request.keys_only {
        assert_eq!(request.range_end, b"archive/cataloh");
    } else {
        assert!(request.range_end.is_empty());
    }
    let value = if request.keys_only {
        Vec::new()
    } else {
        b"ready".to_vec()
    };
    Ok(PbRangeResponse {
        kvs: vec![PbKeyValue {
            key: request.key,
            value,
            ..Default::default()
        }],
        ..Default::default()
    })
}

fn grant(request: PbLeaseGrantRequest) -> Result<PbLeaseGrantResponse, Status> {
    match request.ttl {
        30 => Ok(PbLeaseGrantResponse {
            id: 17,
            ttl: 30,
            ..Default::default()
        }),
        60 => Ok(PbLeaseGrantResponse {
            error: "lease quota exceeded".into(),
            ..Default::default()
        }),
        unexpected => panic!("unexpected lease duration {unexpected}"),
    }
}
