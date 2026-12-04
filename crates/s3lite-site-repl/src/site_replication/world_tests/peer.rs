//! A peer site: a loopback listener that serves the site RPC (gRPC, the calls site replication makes to a peer) and the S3
//! listing of the buckets it holds, and records every call it gets.
use crate::admin_types;
use bytes::Bytes;
use http_body_util::Full;
use hyper_util::rt::{TokioExecutor, TokioIo};
use parking_lot::Mutex;
use s3lite_sitepb::{Perm, SiteBackend, pb};
use std::collections::HashSet;
use std::sync::Arc;
use tonic::Status;
use tower::Service;

pub(crate) const PEER_KEY: &str = "site-replicator-0";
pub(crate) const PEER_SECRET: &str = "peer-replicator-secret";

/// What a peer was asked.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Call {
    Join(pb::JoinRequest),
    Edit(pb::PeerInfo),
    EditState(pb::StateRequest),
    Remove(pb::RemoveRequest),
    Bucket(pb::BucketOpRequest),
    BucketMeta(admin_types::SRBucketMeta),
    MetaInfo,
    /// The (type, name) of the items of the batch; empty for a status request.
    Revisions(Vec<(String, String)>),
    NetPerf,
}

type MetaInfoHook = Arc<dyn Fn() -> futures::future::BoxFuture<'static, ()> + Send + Sync>;

#[derive(Default)]
pub(crate) struct PeerState {
    pub(crate) deployment_id: String,
    pub(crate) calls: Mutex<Vec<Call>>,
    /// The calls (`join`, `edit`, `edit_state`, `remove`, `bucket`, `bucket_configure` (only the setup of replication), `bucket_meta`, `meta_info`, `revisions`, `revisions_batch` (only the calls that carry items), `info`, `idp`,
    /// `net_perf`, and `s3` for the S3 listing) that fail.
    refusing: Mutex<HashSet<&'static str>>,
    /// The IDP settings the peer reports.
    pub(crate) idp: Mutex<admin_types::IDPSettings>,
    /// The metadata the peer reports about itself.
    pub(crate) meta_info: Mutex<admin_types::SRInfo>,
    /// The buckets the peer lists over S3.
    pub(crate) buckets: Mutex<Vec<String>>,
    /// The errors the peer reports for a batch of IAM revisions that carries items.
    pub(crate) revision_errors: Mutex<Vec<String>>,
    /// How many calls that carry items the peer still accepts; the ones after them fail (all of them when unset).
    item_calls_left: Mutex<Option<usize>>,
    /// What happens on this site while the peer answers a request for its meta info.
    meta_info_hook: Mutex<Option<MetaInfoHook>>,
    /// The accounts the peer accepts calls from (access key, secret key): the site replicator, the account of every join
    /// request it got, and the ones it was told to accept.
    credentials: Mutex<Vec<(String, String)>>,
    /// Every IAM item the peer was sent, in order.
    pub(crate) iam_items: Mutex<Vec<admin_types::SRIAMItem>>,
}

impl PeerState {
    pub(crate) fn calls(&self) -> Vec<Call> {
        self.calls.lock().clone()
    }

    pub(crate) fn iam_items(&self) -> Vec<admin_types::SRIAMItem> {
        self.iam_items.lock().clone()
    }

    /// The call fails with an error status from now on.
    pub(crate) fn refuse(&self, call: &'static str) {
        self.refusing.lock().insert(call);
    }

    /// Runs `hook` each time the peer is asked for its meta info, before it answers.
    pub(crate) fn on_meta_info(&self, hook: impl Fn() -> futures::future::BoxFuture<'static, ()> + Send + Sync + 'static) {
        *self.meta_info_hook.lock() = Some(Arc::new(hook));
    }

    /// Only this many more calls that carry IAM items are accepted; the next ones fail.
    pub(crate) fn allow_item_calls(&self, count: usize) {
        *self.item_calls_left.lock() = Some(count);
    }

    /// The peer accepts calls signed with this account too.
    pub(crate) fn accept(&self, access_key: &str, secret_key: &str) {
        self.credentials.lock().push((access_key.into(), secret_key.into()));
    }

    fn gate(&self, call: &'static str) -> Result<(), Status> {
        if self.refusing.lock().contains(call) {
            return Err(Status::unavailable(format!("{call} refused by the peer")));
        }
        Ok(())
    }
}

struct Backend(Arc<PeerState>);

#[async_trait::async_trait]
impl SiteBackend for Backend {
    async fn secret_of(&self, key: &str, _: Perm) -> Option<String> {
        self.0.credentials.lock().iter().rev().find(|(access_key, _)| access_key == key).map(|(_, secret_key)| secret_key.clone())
    }

    async fn info(&self, _: pb::Empty) -> Result<pb::InfoReply, Status> {
        self.0.gate("info")?;
        Ok(pb::InfoReply { deployment_id: self.0.deployment_id.clone() })
    }

    async fn join(&self, request: pb::JoinRequest) -> Result<(), Status> {
        self.0.calls.lock().push(Call::Join(request.clone()));
        self.0.gate("join")?;
        // as a site that joins does: the service account of the request is the one the group calls it with from now on
        self.0.credentials.lock().push((request.svc_acct_access_key, request.svc_acct_secret_key));
        Ok(())
    }

    async fn edit_peer(&self, request: pb::PeerInfo) -> Result<(), Status> {
        self.0.calls.lock().push(Call::Edit(request));
        self.0.gate("edit")
    }

    async fn remove_peer(&self, request: pb::RemoveRequest) -> Result<(), Status> {
        self.0.calls.lock().push(Call::Remove(request));
        self.0.gate("remove")
    }

    async fn edit_state(&self, request: pb::StateRequest) -> Result<(), Status> {
        self.0.calls.lock().push(Call::EditState(request));
        self.0.gate("edit_state")
    }

    async fn meta_info(&self, _: pb::MetaInfoRequest) -> Result<pb::Document, Status> {
        self.0.calls.lock().push(Call::MetaInfo);
        self.0.gate("meta_info")?;
        let hook = self.0.meta_info_hook.lock().clone();
        if let Some(hook) = hook {
            hook().await;
        }
        Ok(pb::Document { json: serde_json::to_vec(&*self.0.meta_info.lock()).unwrap().into() })
    }

    async fn replicate_iam_item(&self, _: pb::Document) -> Result<(), Status> {
        Err(Status::unimplemented("IAM revisions have a dedicated call"))
    }

    async fn iam_revisions(&self, request: pb::IamRevisionsRequest) -> Result<pb::IamRevisionsReply, Status> {
        let items: Vec<(String, String)> = if request.batch_json.is_empty() {
            Vec::new()
        } else {
            let batch: s3lite_iam::IamRevisionBatch = serde_json::from_slice(&request.batch_json).unwrap();
            self.0.iam_items.lock().extend(batch.items.iter().map(|item| item.sriam_item.clone()));
            batch.items.iter().map(|item| (item.sriam_item.type_.clone(), item.sriam_item.name.clone())).collect()
        };
        self.0.calls.lock().push(Call::Revisions(items));
        self.0.gate("revisions")?;
        let carries_items = !request.batch_json.is_empty();
        if carries_items {
            self.0.gate("revisions_batch")?;
            let mut left = self.0.item_calls_left.lock();
            if let Some(count) = left.as_mut() {
                if *count == 0 {
                    return Err(Status::unavailable("no more calls with items are accepted"));
                }
                *count -= 1;
            }
        }
        Ok(pb::IamRevisionsReply {
            version: s3lite_iam::IAM_REVISION_PROTOCOL,
            node: "node-1".into(),
            instance: "instance-1".into(),
            digest: "digest-1".into(),
            errors: if carries_items { self.0.revision_errors.lock().clone() } else { Vec::new() },
        })
    }

    async fn bucket_op(&self, request: pb::BucketOpRequest) -> Result<(), Status> {
        let configures = request.operation == crate::admin_types::CONFIGURE_REPL_BKT_OP.to_string();
        self.0.calls.lock().push(Call::Bucket(request));
        self.0.gate("bucket")?;
        if configures {
            self.0.gate("bucket_configure")?;
        }
        Ok(())
    }

    async fn replicate_bucket_meta(&self, doc: pb::Document) -> Result<(), Status> {
        self.0.calls.lock().push(Call::BucketMeta(serde_json::from_slice(&doc.json).unwrap()));
        self.0.gate("bucket_meta")
    }

    async fn idp_settings(&self, _: pb::Empty) -> Result<pb::Document, Status> {
        self.0.gate("idp")?;
        Ok(pb::Document { json: serde_json::to_vec(&*self.0.idp.lock()).unwrap().into() })
    }

    async fn net_perf(&self, _: pb::NetPerfRequest) -> Result<pb::NetPerfReply, Status> {
        self.0.calls.lock().push(Call::NetPerf);
        self.0.gate("net_perf")?;
        Ok(pb::NetPerfReply { tx: 128, tx_total_duration_nanos: 2_000_000_000, rx: 64, rx_total_duration_nanos: 1_000_000_000, total_conn: 4, error: String::new() })
    }

    async fn dev_null(&self, mut stream: tonic::Streaming<pb::Chunk>) -> Result<(), Status> {
        while stream.message().await?.is_some() {}
        Ok(())
    }
}

type Reply = http::Response<tonic::body::Body>;

fn s3_reply(state: &PeerState) -> Reply {
    let buckets: String = state.buckets.lock().iter().map(|name| format!("<Bucket><Name>{name}</Name><CreationDate>2024-01-01T00:00:00.000Z</CreationDate></Bucket>")).collect();
    let body = format!("<ListAllMyBucketsResult><Owner><ID>owner</ID><DisplayName>owner</DisplayName></Owner><Buckets>{buckets}</Buckets></ListAllMyBucketsResult>");
    http::Response::builder().status(200).header("content-type", "application/xml").body(tonic::body::Body::new(Full::new(Bytes::from(body)))).unwrap()
}

async fn answer(mut routes: tonic::service::Routes, state: Arc<PeerState>, request: http::Request<hyper::body::Incoming>) -> Result<Reply, std::convert::Infallible> {
    let is_rpc = request.headers().get("content-type").and_then(|value| value.to_str().ok()).is_some_and(|value| value.starts_with("application/grpc"));
    if !is_rpc {
        if state.gate("s3").is_err() {
            let refused = http::Response::builder().status(500).header("content-type", "application/xml").body(tonic::body::Body::new(Full::new(Bytes::from("<Error><Code>InternalError</Code><Message>the listing is refused</Message></Error>")))).unwrap();
            return Ok(refused);
        }
        return Ok(s3_reply(&state));
    }
    routes.call(request).await.map(|response| response.map(tonic::body::Body::new))
}

/// Starts a peer with the deployment id `deployment_id`: the state to look at and the `host:port` it listens on.
pub(crate) async fn start(deployment_id: &str) -> (Arc<PeerState>, String) {
    let meta_info = admin_types::SRInfo { deployment_id: deployment_id.into(), ..Default::default() };
    let state = Arc::new(PeerState { deployment_id: deployment_id.into(), meta_info: Mutex::new(meta_info), credentials: Mutex::new(vec![(PEER_KEY.into(), PEER_SECRET.into())]), ..Default::default() });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let routes = s3lite_sitepb::routes(Backend(state.clone()));
    let served = state.clone();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else { return };
            let (routes, state) = (routes.clone(), served.clone());
            let service = hyper::service::service_fn(move |request: http::Request<hyper::body::Incoming>| answer(routes.clone(), state.clone(), request));
            tokio::spawn(async move {
                let _ = hyper_util::server::conn::auto::Builder::new(TokioExecutor::new()).serve_connection(TokioIo::new(stream), service).await;
            });
        }
    });
    (state, address)
}
