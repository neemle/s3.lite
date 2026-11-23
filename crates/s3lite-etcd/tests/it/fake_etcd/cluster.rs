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

/// The state of the fake cluster.
#[derive(Default)]
pub(super) struct Cluster {
    /// key -> (value, lease)
    pub(super) keys: BTreeMap<Vec<u8>, (Vec<u8>, i64)>,
    /// lease -> ttl in seconds
    pub(super) leases: BTreeMap<i64, i64>,
    pub(super) next_lease: i64,
    /// lock name -> the lease that holds it
    pub(super) locks: HashMap<Vec<u8>, i64>,
    /// grant answers with an error text instead of an id
    pub(super) grant_error: Option<String>,
    /// the watch answers with a canceled response
    pub(super) cancel_watches: bool,
    /// the watch is confirmed and then ends
    pub(super) end_watches: bool,
    /// the status call never answers
    pub(super) hang_status: bool,
    /// range calls never answer
    pub(super) hang_range: bool,
}
