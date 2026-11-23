use etcd_client::proto::{
    PbAlarmRequest, PbAlarmResponse, PbCompactionRequest, PbCompactionResponse,
    PbDefragmentRequest, PbDefragmentResponse, PbDeleteRequest, PbDeleteResponse,
    PbDowngradeRequest, PbDowngradeResponse, PbEvent, PbHashKvRequest, PbHashKvResponse,
    PbHashRequest, PbHashResponse, PbKeyValue, PbKvServer, PbKvService, PbLeaseGrantRequest,
    PbLeaseGrantResponse, PbLeaseKeepAliveRequest, PbLeaseKeepAliveResponse, PbLeaseLeasesRequest,
    PbLeaseLeasesResponse, PbLeaseRevokeRequest, PbLeaseRevokeResponse, PbLeaseServer,
    PbLeaseService, PbLeaseTimeToLiveRequest, PbLeaseTimeToLiveResponse, PbMaintenanceServer,
    PbMaintenanceService, PbMoveLeaderRequest, PbMoveLeaderResponse, PbPutRequest, PbPutResponse,
    PbRangeRequest, PbRangeResponse, PbRangeStreamResponse, PbSnapshotRequest, PbSnapshotResponse,
    PbStatusRequest, PbStatusResponse, PbTxnRequest, PbTxnResponse, PbWatchRequest,
    PbWatchRequestUnion, PbWatchResponse, PbWatchServer, PbWatchService,
};
use futures::future::BoxFuture;
use parking_lot::Mutex;
use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::sync::{Notify, broadcast, mpsc};
use tonic::codegen::tokio_stream::wrappers::ReceiverStream;
use tonic::{Request, Response, Status, Streaming};
use crate::fake_etcd::constants::{DELETE, PUT};
use crate::fake_etcd::shared::Shared;
use crate::fake_etcd::free_lock::matches;

#[derive(Clone)]
pub(super) struct Services(pub(super) Arc<Shared>);

#[tonic::async_trait]
impl PbKvService for Services {
    async fn range(&self, request: Request<PbRangeRequest>) -> Result<Response<PbRangeResponse>, Status> {
        if self.0.cluster.lock().hang_range {
            std::future::pending::<()>().await;
        }
        let request = request.into_inner();
        let cluster = self.0.cluster.lock();
        let kvs: Vec<PbKeyValue> = cluster
            .keys
            .iter()
            .filter(|(key, _)| matches(key, &request.key, &request.range_end))
            .map(|(key, (value, lease))| PbKeyValue { key: key.clone(), value: if request.keys_only { Vec::new() } else { value.clone() }, lease: *lease, ..Default::default() })
            .collect();
        Ok(Response::new(PbRangeResponse { count: kvs.len() as i64, kvs, ..Default::default() }))
    }

    type RangeStreamStream = futures::stream::Pending<Result<PbRangeStreamResponse, Status>>;

    async fn range_stream(&self, _: Request<PbRangeRequest>) -> Result<Response<Self::RangeStreamStream>, Status> {
        Err(Status::unimplemented("range_stream"))
    }

    async fn put(&self, request: Request<PbPutRequest>) -> Result<Response<PbPutResponse>, Status> {
        let request = request.into_inner();
        let mut cluster = self.0.cluster.lock();
        if request.lease != 0 && !cluster.leases.contains_key(&request.lease) {
            return Err(Status::not_found("etcdserver: requested lease not found"));
        }
        cluster.keys.insert(request.key.clone(), (request.value, request.lease));
        let _ = self.0.changes.send((PUT, request.key));
        Ok(Response::new(PbPutResponse::default()))
    }

    async fn delete_range(&self, request: Request<PbDeleteRequest>) -> Result<Response<PbDeleteResponse>, Status> {
        let request = request.into_inner();
        let mut cluster = self.0.cluster.lock();
        let doomed: Vec<Vec<u8>> = cluster.keys.keys().filter(|key| matches(key, &request.key, &request.range_end)).cloned().collect();
        for key in &doomed {
            cluster.keys.remove(key);
            let _ = self.0.changes.send((DELETE, key.clone()));
        }
        Ok(Response::new(PbDeleteResponse { deleted: doomed.len() as i64, ..Default::default() }))
    }

    async fn txn(&self, _: Request<PbTxnRequest>) -> Result<Response<PbTxnResponse>, Status> {
        Err(Status::unimplemented("txn"))
    }

    async fn compact(&self, _: Request<PbCompactionRequest>) -> Result<Response<PbCompactionResponse>, Status> {
        Err(Status::unimplemented("compact"))
    }
}

#[tonic::async_trait]
impl PbLeaseService for Services {
    async fn lease_grant(&self, request: Request<PbLeaseGrantRequest>) -> Result<Response<PbLeaseGrantResponse>, Status> {
        let ttl = request.into_inner().ttl;
        let mut cluster = self.0.cluster.lock();
        if let Some(error) = cluster.grant_error.take() {
            return Ok(Response::new(PbLeaseGrantResponse { error, ..Default::default() }));
        }
        cluster.next_lease += 1;
        let id = cluster.next_lease;
        cluster.leases.insert(id, ttl);
        Ok(Response::new(PbLeaseGrantResponse { id, ttl, ..Default::default() }))
    }

    async fn lease_revoke(&self, request: Request<PbLeaseRevokeRequest>) -> Result<Response<PbLeaseRevokeResponse>, Status> {
        self.0.drop_lease(request.into_inner().id);
        Ok(Response::new(PbLeaseRevokeResponse::default()))
    }

    type LeaseKeepAliveStream = ReceiverStream<Result<PbLeaseKeepAliveResponse, Status>>;

    async fn lease_keep_alive(&self, request: Request<Streaming<PbLeaseKeepAliveRequest>>) -> Result<Response<Self::LeaseKeepAliveStream>, Status> {
        let mut requests = request.into_inner();
        let (answers, stream) = mpsc::channel(8);
        let shared = self.0.clone();
        tokio::spawn(async move {
            while let Ok(Some(renewal)) = requests.message().await {
                let id = renewal.id;
                let ttl = shared.cluster.lock().leases.get(&id).copied().unwrap_or(0);
                if answers.send(Ok(PbLeaseKeepAliveResponse { id, ttl, ..Default::default() })).await.is_err() {
                    return;
                }
            }
        });
        Ok(Response::new(ReceiverStream::new(stream)))
    }

    async fn lease_time_to_live(&self, _: Request<PbLeaseTimeToLiveRequest>) -> Result<Response<PbLeaseTimeToLiveResponse>, Status> {
        Err(Status::unimplemented("lease_time_to_live"))
    }

    async fn lease_leases(&self, _: Request<PbLeaseLeasesRequest>) -> Result<Response<PbLeaseLeasesResponse>, Status> {
        Err(Status::unimplemented("lease_leases"))
    }
}

#[tonic::async_trait]
impl PbWatchService for Services {
    type WatchStream = ReceiverStream<Result<PbWatchResponse, Status>>;

    async fn watch(&self, request: Request<Streaming<PbWatchRequest>>) -> Result<Response<Self::WatchStream>, Status> {
        let mut requests = request.into_inner();
        let (answers, stream) = mpsc::channel(8);
        let shared = self.0.clone();
        let mut changes = self.0.changes.subscribe();
        tokio::spawn(async move {
            let Ok(Some(PbWatchRequest { request_union: Some(PbWatchRequestUnion::CreateRequest(create)) })) = requests.message().await else { return };
            let created = PbWatchResponse { created: true, watch_id: 1, ..Default::default() };
            if answers.send(Ok(created)).await.is_err() {
                return;
            }
            if shared.cluster.lock().cancel_watches {
                let canceled = PbWatchResponse { canceled: true, cancel_reason: "compacted".to_string(), watch_id: 1, ..Default::default() };
                let _ = answers.send(Ok(canceled)).await;
                return;
            }
            if shared.cluster.lock().end_watches {
                return;
            }
            while let Ok((kind, key)) = changes.recv().await {
                if matches(&key, &create.key, &create.range_end) {
                    let event = PbEvent { r#type: kind, kv: Some(PbKeyValue { key, ..Default::default() }), ..Default::default() };
                    let _ = answers.send(Ok(PbWatchResponse { watch_id: 1, events: vec![event], ..Default::default() })).await;
                }
            }
        });
        Ok(Response::new(ReceiverStream::new(stream)))
    }
}

#[tonic::async_trait]
impl PbMaintenanceService for Services {
    async fn alarm(&self, _: Request<PbAlarmRequest>) -> Result<Response<PbAlarmResponse>, Status> {
        Err(Status::unimplemented("alarm"))
    }

    async fn status(&self, _: Request<PbStatusRequest>) -> Result<Response<PbStatusResponse>, Status> {
        if self.0.cluster.lock().hang_status {
            std::future::pending::<()>().await;
        }
        Ok(Response::new(PbStatusResponse::default()))
    }

    async fn defragment(&self, _: Request<PbDefragmentRequest>) -> Result<Response<PbDefragmentResponse>, Status> {
        Err(Status::unimplemented("defragment"))
    }

    async fn hash(&self, _: Request<PbHashRequest>) -> Result<Response<PbHashResponse>, Status> {
        Err(Status::unimplemented("hash"))
    }

    async fn hash_kv(&self, _: Request<PbHashKvRequest>) -> Result<Response<PbHashKvResponse>, Status> {
        Err(Status::unimplemented("hash_kv"))
    }

    type SnapshotStream = futures::stream::Pending<Result<PbSnapshotResponse, Status>>;

    async fn snapshot(&self, _: Request<PbSnapshotRequest>) -> Result<Response<Self::SnapshotStream>, Status> {
        Err(Status::unimplemented("snapshot"))
    }

    async fn move_leader(&self, _: Request<PbMoveLeaderRequest>) -> Result<Response<PbMoveLeaderResponse>, Status> {
        Err(Status::unimplemented("move_leader"))
    }

    async fn downgrade(&self, _: Request<PbDowngradeRequest>) -> Result<Response<PbDowngradeResponse>, Status> {
        Err(Status::unimplemented("downgrade"))
    }
}
