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

#[tokio::test]
async fn grpc_key_and_lease_calls_carry_their_parameters_to_the_channel() {
    let config = config();
    let backend = GrpcBackend::after_dial(&config, ready(dial(&config, key_rpcs).await))
        .await
        .unwrap();
    assert_eq!(backend.endpoints(), config.endpoints);
    let key = b"archive/catalog".to_vec();
    assert_eq!(
        backend.range(key.clone(), false, false).await.unwrap(),
        [(key.clone(), b"ready".to_vec())]
    );
    assert_eq!(
        backend.range(key.clone(), true, true).await.unwrap(),
        [(key.clone(), Vec::new())]
    );
    backend.put(key.clone(), b"ready".to_vec(), 0).await.unwrap();
    let lease = backend.grant(30).await.unwrap();
    assert_eq!(lease, 17);
    backend.put(key.clone(), b"ready".to_vec(), lease).await.unwrap();
    backend.lock(b"archive/lock".to_vec(), lease).await.unwrap();
    backend.delete(key.clone(), false).await.unwrap();
    backend.delete(key, true).await.unwrap();
    backend.revoke(lease).await.unwrap();
    assert_eq!(backend.grant(60).await.unwrap_err().to_string(), "lease quota exceeded");
}

#[tokio::test(start_paused = true)]
async fn connecting_requires_a_successful_status_reply_before_the_dial_deadline() {
    let mut config = config();
    config.dial_timeout = Duration::from_secs(3);
    let denied = dial(&config, |request: Request| async move {
        assert_eq!(request.uri().path(), "/etcdserverpb.Maintenance/Status");
        Ok(unary(request, |_: PbStatusRequest| {
            Err::<PbStatusResponse, _>(Status::permission_denied("no status"))
        })
        .await)
    })
    .await;
    let error = GrpcBackend::after_dial(&config, ready(denied)).await.err().unwrap();
    assert!(error.to_string().contains("no status"));

    let stalled = dial(&config, |request: Request| async move {
        assert_eq!(request.uri().path(), "/etcdserverpb.Maintenance/Status");
        std::future::pending().await
    })
    .await;
    let error = GrpcBackend::after_dial(&config, ready(stalled)).await.err().unwrap();
    assert_eq!(error.downcast_ref(), Some(&s3lite_ctx::CtxError::DeadlineExceeded));

    config.endpoints.clear();
    let no_endpoints = dial(&config, key_rpcs).await;
    let error = GrpcBackend::after_dial(&config, ready(no_endpoints))
        .await
        .err()
        .unwrap();
    assert!(error.to_string().contains("empty endpoints"));
}

#[tokio::test(start_paused = true)]
async fn connected_clients_use_the_namespace_and_the_configured_call_timeout() {
    use crate::EtcdClient;

    let mut config = config();
    let backend = GrpcBackend::after_dial(&config, ready(dial(&config, key_rpcs).await)).await;
    let client = EtcdClient::after_dial(&config, "archive/", ready(backend))
        .await
        .unwrap();
    assert_eq!(client.get("catalog").await.unwrap().unwrap(), b"ready");

    config.call_timeout = Duration::from_secs(4);
    let dial = dial(&config, |request: Request| async move {
        if request.uri().path() == "/etcdserverpb.KV/Range" {
            return std::future::pending().await;
        }
        key_rpcs(request).await
    })
    .await;
    let backend = GrpcBackend::after_dial(&config, ready(dial)).await;
    let client = EtcdClient::after_dial(&config, "archive/", ready(backend))
        .await
        .unwrap();
    let start = tokio::time::Instant::now();
    let error = client.get("catalog").await.unwrap_err();
    assert_eq!(error.downcast_ref(), Some(&s3lite_ctx::CtxError::DeadlineExceeded));
    assert_eq!(start.elapsed(), Duration::from_secs(4));

    config.endpoints.clear();
    let failed = GrpcBackend::connect(&config).await;
    let error = EtcdClient::after_dial(&config, "archive/", ready(failed))
        .await
        .err()
        .unwrap();
    assert!(error.to_string().contains("empty endpoints"));
}

#[test]
fn grpc_options_accept_keepalive_credentials_and_empty_tls_configuration() {
    let mut client_config = config();
    client_config.keep_alive_time = Duration::from_secs(15);
    client_config.username = "unit-user".into();
    assert!(connect_options(&client_config).is_ok());
    client_config.keep_alive_timeout = Duration::from_secs(3);
    client_config.tls = Some(EtcdTls::default());
    assert!(connect_options(&client_config).is_ok());
}

#[tokio::test]
async fn grpc_tls_configuration_reports_missing_identity_files_before_dialing() {
    let files = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/reference_tls");
    let cert = files.join("valid.crt").to_string_lossy().into_owned();
    let key = files.join("valid.key").to_string_lossy().into_owned();
    let missing = files.join("missing-identity.pem").to_string_lossy().into_owned();
    let usable = EtcdTls {
        ca_pem: std::fs::read(files.join("ca1.pem")).unwrap(),
        client_cert_file: cert.clone(),
        client_key_file: key.clone(),
    };
    assert!(tls_options(&usable).is_ok());
    let incomplete = EtcdTls {
        client_cert_file: cert.clone(),
        ..Default::default()
    };
    assert!(tls_options(&incomplete).is_ok());
    let mut client_config = config();
    for (cert, key) in [(missing.clone(), key), (cert, missing.clone())] {
        client_config.tls = Some(EtcdTls {
            client_cert_file: cert,
            client_key_file: key,
            ..Default::default()
        });
        let error = GrpcBackend::connect(&client_config).await.err().unwrap();
        assert!(error.to_string().contains(&missing));
    }
}
