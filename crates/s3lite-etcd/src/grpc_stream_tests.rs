use super::{Request, Response, config, dial, key_rpcs, ready};
use crate::grpc::GrpcBackend;
use crate::{KvBackend, RawEvent};
use etcd_client::proto::{
    PbEvent, PbKeyValue, PbLeaseKeepAliveRequest, PbLeaseKeepAliveResponse, PbWatchRequest, PbWatchRequestUnion,
    PbWatchResponse,
};
use futures::{Stream, StreamExt, stream};
use std::future::Future;
use std::pin::Pin;
use tonic::server::{Grpc, StreamingService};
use tonic::{Status, Streaming};

type Replies<T> = Pin<Box<dyn Stream<Item = Result<T, Status>> + Send>>;

struct Call<F>(F);

impl<F, Fut, Input, Output> StreamingService<Input> for Call<F>
where
    F: FnMut(Streaming<Input>) -> Fut,
    Fut: Future<Output = Result<tonic::Response<Replies<Output>>, Status>>,
{
    type Response = Output;
    type ResponseStream = Replies<Output>;
    type Future = Fut;

    fn call(&mut self, request: tonic::Request<Streaming<Input>>) -> Self::Future {
        (self.0)(request.into_inner())
    }
}

async fn stream_call<Input, Output, Fut>(
    request: Request,
    handler: impl FnMut(Streaming<Input>) -> Fut + Send,
) -> Response
where
    Input: prost::Message + Default + Send + 'static,
    Output: prost::Message + Send + 'static,
    Fut: Future<Output = Result<tonic::Response<Replies<Output>>, Status>> + Send,
{
    Grpc::new(tonic_prost::ProstCodec::default())
        .streaming(Call(handler), request)
        .await
}

async fn streams(request: Request) -> Result<Response, tower::BoxError> {
    Ok(match request.uri().path() {
        "/etcdserverpb.Watch/Watch" => stream_call(request, watch_replies).await,
        "/etcdserverpb.Lease/LeaseKeepAlive" => stream_call(request, lease_replies).await,
        _ => return key_rpcs(request).await,
    })
}

async fn watch_replies(
    mut input: Streaming<PbWatchRequest>,
) -> Result<tonic::Response<Replies<PbWatchResponse>>, Status> {
    let Some(PbWatchRequestUnion::CreateRequest(start)) = input.message().await?.unwrap().request_union else {
        panic!("the client must begin by creating a watch");
    };
    let created = PbWatchResponse {
        created: true,
        watch_id: 7,
        ..Default::default()
    };
    let outcome = match start.key.as_slice() {
        b"archive/" => {
            assert_eq!(start.range_end, b"archive0");
            Ok(PbWatchResponse {
                watch_id: 7,
                events: vec![event(0, b"archive/new"), event(1, b"archive/old")],
                ..Default::default()
            })
        }
        b"retired/" => Ok(PbWatchResponse {
            watch_id: 7,
            canceled: true,
            cancel_reason: "watch was canceled by the cluster".into(),
            ..Default::default()
        }),
        b"offline/" => Err(Status::unavailable("cluster went offline")),
        unexpected => panic!("unexpected watch prefix {unexpected:?}"),
    };
    Ok(tonic::Response::new(Box::pin(stream::iter([Ok(created), outcome]))))
}

fn event(kind: i32, key: &[u8]) -> PbEvent {
    PbEvent {
        r#type: kind,
        kv: Some(PbKeyValue {
            key: key.to_vec(),
            ..Default::default()
        }),
        ..Default::default()
    }
}

async fn lease_replies(
    mut input: Streaming<PbLeaseKeepAliveRequest>,
) -> Result<tonic::Response<Replies<PbLeaseKeepAliveResponse>>, Status> {
    let id = input.message().await?.unwrap().id;
    let first = PbLeaseKeepAliveResponse {
        id,
        ttl: if id == 19 { 0 } else { 30 },
        ..Default::default()
    };
    let renewed = stream::once(async move {
        assert_eq!(input.message().await?.unwrap().id, id);
        if id == 20 {
            return Err(Status::unavailable("lease channel failed"));
        }
        Ok(PbLeaseKeepAliveResponse {
            id,
            ttl: if id == 17 { 30 } else { 0 },
            ..Default::default()
        })
    });
    Ok(tonic::Response::new(Box::pin(stream::iter([Ok(first)]).chain(renewed))))
}

async fn backend() -> GrpcBackend {
    let config = config();
    GrpcBackend::after_dial(&config, ready(dial(&config, streams).await))
        .await
        .unwrap()
}

#[tokio::test]
async fn a_grpc_watch_skips_registration_and_reports_changes_until_the_stream_ends() {
    let backend = backend().await;
    let mut watch = backend.watch(b"archive/".to_vec()).await.unwrap();
    let expected = [
        RawEvent::Put(b"archive/new".to_vec()),
        RawEvent::Delete(b"archive/old".to_vec()),
    ];
    assert_eq!(watch.next().await.unwrap().unwrap(), expected);
    assert_eq!(watch.next().await.unwrap(), None);
}

#[tokio::test]
async fn a_grpc_watch_distinguishes_server_cancellation_from_a_transport_failure() {
    let backend = backend().await;
    let mut retired = backend.watch(b"retired/".to_vec()).await.unwrap();
    assert_eq!(
        retired.next().await.unwrap_err().to_string(),
        "etcd watch canceled: watch was canceled by the cluster"
    );
    let mut offline = backend.watch(b"offline/".to_vec()).await.unwrap();
    assert!(
        offline
            .next()
            .await
            .unwrap_err()
            .to_string()
            .contains("cluster went offline")
    );
}

#[tokio::test]
async fn grpc_lease_renewal_distinguishes_a_live_lease_from_expiry_and_an_unavailable_channel() {
    let backend = backend().await;
    backend.keep_alive(17).await.unwrap();
    assert_eq!(
        backend.keep_alive(18).await.unwrap_err().to_string(),
        "lease 18 is gone"
    );
    assert!(
        backend
            .keep_alive(19)
            .await
            .unwrap_err()
            .to_string()
            .contains("lease not found")
    );
    assert!(
        backend
            .keep_alive(20)
            .await
            .unwrap_err()
            .to_string()
            .contains("lease channel failed")
    );
}
