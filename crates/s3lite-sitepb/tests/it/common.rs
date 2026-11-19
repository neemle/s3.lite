//! Shared fixtures: a backend that records its calls, and clients over in-memory pipes.
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::service::TowerToHyperService;
use s3lite_sitepb::pb::{self, site_client::SiteClient};
use s3lite_sitepb::{KEY_HEADER, Perm, Rpc, SiteBackend, TIME_HEADER, TOKEN_HEADER, token};
use std::sync::Mutex;
use tonic::Status;

pub const KEY: &str = "site-replicator-0";
pub const SECRET: &str = "s3cr3t-of-the-site-account";

/// A backend that records the calls it gets. The account `KEY` may do everything, `reader` only reads the info.
#[derive(Default, Clone)]
pub struct Fake {
    pub log: std::sync::Arc<Mutex<Vec<String>>>,
}

#[async_trait::async_trait]
impl SiteBackend for Fake {
    async fn secret_of(&self, access_key: &str, perm: Perm) -> Option<String> {
        match (access_key, perm) {
            (KEY, _) => Some(SECRET.to_string()),
            ("reader", Perm::Info | Perm::ServerInfo) => Some("reader-secret".to_string()),
            _ => None,
        }
    }
    async fn info(&self, _: pb::Empty) -> Result<pb::InfoReply, Status> {
        Ok(pb::InfoReply { deployment_id: "dep-1".into() })
    }
    async fn join(&self, request: pb::JoinRequest) -> Result<(), Status> {
        let mut peers: Vec<_> = request.peers.keys().cloned().collect();
        peers.sort();
        self.log.lock().unwrap().push(format!("join {} {}", request.svc_acct_access_key, peers.join(",")));
        Ok(())
    }
    async fn edit_peer(&self, request: pb::PeerInfo) -> Result<(), Status> {
        self.log.lock().unwrap().push(format!("edit {} {}", request.deployment_id, request.endpoint));
        Ok(())
    }
    async fn remove_peer(&self, request: pb::RemoveRequest) -> Result<(), Status> {
        if request.site_names.is_empty() && !request.remove_all {
            return Err(Status::invalid_argument("nothing to remove"));
        }
        self.log.lock().unwrap().push(format!("remove {} {}", request.site_names.join(","), request.remove_all));
        Ok(())
    }
    async fn edit_state(&self, _: pb::StateRequest) -> Result<(), Status> {
        Ok(())
    }
    async fn meta_info(&self, _: pb::MetaInfoRequest) -> Result<pb::Document, Status> {
        Ok(pb::Document { json: bytes_of(b"{\"enabled\":true}") })
    }
    async fn replicate_iam_item(&self, _: pb::Document) -> Result<(), Status> {
        Ok(())
    }
    async fn iam_revisions(&self, request: pb::IamRevisionsRequest) -> Result<pb::IamRevisionsReply, Status> {
        let errors = if request.batch_json.is_empty() { vec![] } else { vec!["item 0: refused".to_string()] };
        Ok(pb::IamRevisionsReply { version: 1, node: "n1".into(), instance: "i1".into(), digest: "d1".into(), errors })
    }
    async fn bucket_op(&self, _: pb::BucketOpRequest) -> Result<(), Status> {
        Ok(())
    }
    async fn replicate_bucket_meta(&self, _: pb::Document) -> Result<(), Status> {
        Ok(())
    }
    async fn idp_settings(&self, _: pb::Empty) -> Result<pb::Document, Status> {
        Ok(pb::Document::default())
    }
    async fn net_perf(&self, _: pb::NetPerfRequest) -> Result<pb::NetPerfReply, Status> {
        Ok(pb::NetPerfReply::default())
    }
    async fn dev_null(&self, mut body: tonic::Streaming<pb::Chunk>) -> Result<(), Status> {
        let mut total = 0;
        while let Some(chunk) = body.message().await? {
            total += chunk.data.len();
        }
        self.log.lock().unwrap().push(format!("devnull {total}"));
        Ok(())
    }
}

pub fn bytes_of(test_bytes: &[u8]) -> bytes::Bytes {
    bytes::Bytes::copy_from_slice(test_bytes)
}

/// Starts the server on one end of a pipe and returns the other end.
pub fn serve(fake: &Fake) -> tokio::io::DuplexStream {
    let (client, server) = tokio::io::duplex(1 << 20);
    let service = TowerToHyperService::new(s3lite_sitepb::routes(fake.clone()));
    tokio::spawn(async move {
        let _ = hyper::server::conn::http2::Builder::new(TokioExecutor::new()).serve_connection(TokioIo::new(server), service).await;
    });
    client
}

pub fn client(fake: &Fake, key: &str, secret: &str) -> Rpc {
    s3lite_sitepb::over(serve(fake), key, secret).unwrap()
}

/// A client that adds no token: the test sets the metadata of the call itself.
pub fn unsigned(fake: &Fake) -> SiteClient<tonic::transport::Channel> {
    let slot = std::sync::Arc::new(Mutex::new(Some(serve(fake))));
    let connector = tower::service_fn(move |_: http::Uri| {
        let io = slot.lock().unwrap().take().map(TokioIo::new);
        std::future::ready(io.ok_or_else(|| std::io::Error::other("used")))
    });
    SiteClient::new(tonic::transport::Endpoint::from_static("http://site.test").connect_with_connector_lazy(connector))
}

pub fn signed_request<T>(message: T, key: &str, secret: &str, path: &str, time: i64) -> tonic::Request<T> {
    let mut req = tonic::Request::new(message);
    let md = req.metadata_mut();
    md.insert(KEY_HEADER, key.parse().unwrap());
    md.insert(TIME_HEADER, time.to_string().parse().unwrap());
    md.insert(TOKEN_HEADER, token(secret, path, time).parse().unwrap());
    req
}

pub fn peer(endpoint: &str) -> pb::PeerInfo {
    pb::PeerInfo { endpoint: endpoint.into(), name: "site2".into(), deployment_id: "dep-2".into(), ..Default::default() }
}
