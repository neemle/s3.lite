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
use crate::fake_etcd::constants::DELETE;
use crate::fake_etcd::cluster::Cluster;

pub(super) struct Shared {
    pub(super) cluster: Mutex<Cluster>,
    pub(super) changes: broadcast::Sender<(i32, Vec<u8>)>,
    pub(super) lock_released: Notify,
}

impl Shared {
pub(super) fn drop_lease(&self, lease: i64) {
        let mut cluster = self.cluster.lock();
        cluster.leases.remove(&lease);
        let attached: Vec<Vec<u8>> = cluster.keys.iter().filter(|(_, (_, owner))| *owner == lease).map(|(key, _)| key.clone()).collect();
        for key in attached {
            cluster.keys.remove(&key);
            let _ = self.changes.send((DELETE, key));
        }
        cluster.locks.retain(|_, holder| *holder != lease);
        drop(cluster);
        self.lock_released.notify_waiters();
    }
}
