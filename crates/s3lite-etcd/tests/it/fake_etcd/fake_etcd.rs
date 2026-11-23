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
use crate::fake_etcd::cluster::Cluster;
use crate::fake_etcd::shared::Shared;
use crate::fake_etcd::services::Services;
use crate::fake_etcd::free_lock::{free_address, wait_until_listening};
use crate::fake_etcd::lock_server::LockServer;

/// A running fake etcd; it stops when dropped.
pub struct FakeEtcd {
    endpoint: String,
    shared: Arc<Shared>,
    server: tokio::task::JoinHandle<()>,
}

impl FakeEtcd {
/// Serves on a free loopback port, plain HTTP/2.
    pub async fn start() -> FakeEtcd {
        FakeEtcd::start_with(tonic::transport::Server::builder()).await
    }

/// Serves with the given server settings (TLS, for one).
    pub async fn start_with(mut builder: tonic::transport::Server) -> FakeEtcd {
        let (changes, _) = broadcast::channel(64);
        let shared = Arc::new(Shared { cluster: Mutex::new(Cluster { next_lease: 100, ..Default::default() }), changes, lock_released: Notify::new() });
        let services = Services(shared.clone());
        let address = free_address();
        let router = builder
            .add_service(PbKvServer::new(services.clone()))
            .add_service(PbLeaseServer::new(services.clone()))
            .add_service(PbWatchServer::new(services.clone()))
            .add_service(PbMaintenanceServer::new(services.clone()))
            .add_service(LockServer(services));
        let server = tokio::spawn(async move {
            let _ = router.serve(address).await;
        });
        wait_until_listening(address).await;
        FakeEtcd { endpoint: format!("http://{address}"), shared, server }
    }

pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

/// The value of a key, straight from the store.
    pub fn value(&self, key: &str) -> Option<Vec<u8>> {
        self.shared.cluster.lock().keys.get(key.as_bytes()).map(|(value, _)| value.clone())
    }

/// The number of leases that are alive.
    pub fn lease_count(&self) -> usize {
        self.shared.cluster.lock().leases.len()
    }

/// Every lease expires at once (their keys and locks go with them).
    pub fn expire_leases(&self) {
        let leases: Vec<i64> = self.shared.cluster.lock().leases.keys().copied().collect();
        for lease in leases {
            self.shared.drop_lease(lease);
        }
    }

/// The next grant answers with this error text.
    pub fn fail_grants(&self, message: &str) {
        self.shared.cluster.lock().grant_error = Some(message.to_string());
    }

/// New watches are answered with a cancellation.
    pub fn cancel_watches(&self) {
        self.shared.cluster.lock().cancel_watches = true;
    }

/// New watches are confirmed and then end.
    pub fn end_watches(&self) {
        self.shared.cluster.lock().end_watches = true;
    }

/// Range calls (reads) are never answered.
    pub fn hang_reads(&self) {
        self.shared.cluster.lock().hang_range = true;
    }

/// The status call (the first thing a client asks a member) is never answered.
    pub fn hang_status(&self) {
        self.shared.cluster.lock().hang_status = true;
    }
}

impl Drop for FakeEtcd {
    fn drop(&mut self) {
        self.server.abort();
    }
}
