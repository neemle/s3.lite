//! The Site service and its client over an in-memory pipe, with a fake backend: calls, token checks and permissions.
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::service::TowerToHyperService;
use s3lite_sitepb::pb::{self, site_client::SiteClient};
use s3lite_sitepb::{KEY_HEADER, Perm, Rpc, SERVICE_PREFIX, SiteBackend, TIME_HEADER, TOKEN_HEADER, now_nanos, token};
use std::sync::Mutex;
use tonic::{Code, Status};

const KEY: &str = "site-replicator-0";
const SECRET: &str = "s3cr3t-of-the-site-account";

/// A backend that records the calls it gets. The account `KEY` may do everything, `reader` only reads the info.
#[derive(Default, Clone)]
struct Fake {
    log: std::sync::Arc<Mutex<Vec<String>>>,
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

fn bytes_of(b: &[u8]) -> bytes::Bytes {
    bytes::Bytes::copy_from_slice(b)
}

/// Starts the server on one end of a pipe and returns the other end.
fn serve(fake: &Fake) -> tokio::io::DuplexStream {
    let (client, server) = tokio::io::duplex(1 << 20);
    let service = TowerToHyperService::new(s3lite_sitepb::routes(fake.clone()));
    tokio::spawn(async move {
        let _ = hyper::server::conn::http2::Builder::new(TokioExecutor::new()).serve_connection(TokioIo::new(server), service).await;
    });
    client
}

fn client(fake: &Fake, key: &str, secret: &str) -> Rpc {
    s3lite_sitepb::over(serve(fake), key, secret).unwrap()
}

/// A client that adds no token: the test sets the metadata of the call itself.
fn unsigned(fake: &Fake) -> SiteClient<tonic::transport::Channel> {
    let slot = std::sync::Arc::new(Mutex::new(Some(serve(fake))));
    let connector = tower::service_fn(move |_: http::Uri| {
        let io = slot.lock().unwrap().take().map(TokioIo::new);
        std::future::ready(io.ok_or_else(|| std::io::Error::other("used")))
    });
    SiteClient::new(tonic::transport::Endpoint::from_static("http://site.test").connect_with_connector_lazy(connector))
}

fn signed_request<T>(message: T, key: &str, secret: &str, path: &str, time: i64) -> tonic::Request<T> {
    let mut req = tonic::Request::new(message);
    let md = req.metadata_mut();
    md.insert(KEY_HEADER, key.parse().unwrap());
    md.insert(TIME_HEADER, time.to_string().parse().unwrap());
    md.insert(TOKEN_HEADER, token(secret, path, time).parse().unwrap());
    req
}

fn peer(endpoint: &str) -> pb::PeerInfo {
    pb::PeerInfo { endpoint: endpoint.into(), name: "site2".into(), deployment_id: "dep-2".into(), ..Default::default() }
}

#[tokio::test]
async fn join_edit_and_remove_reach_the_backend() {
    let fake = Fake::default();
    let mut rpc = client(&fake, KEY, SECRET);
    assert_eq!(rpc.info(pb::Empty {}).await.unwrap().into_inner().deployment_id, "dep-1");
    let peers = [("dep-1".to_string(), peer("http://a:9000")), ("dep-2".to_string(), peer("http://b:9000"))].into();
    rpc.join(pb::JoinRequest { svc_acct_access_key: "sr-key".into(), peers, ..Default::default() }).await.unwrap();
    rpc.edit_peer(peer("http://c:9000")).await.unwrap();
    rpc.remove_peer(pb::RemoveRequest { site_names: vec!["site2".into()], ..Default::default() }).await.unwrap();
    let log = fake.log.lock().unwrap().clone();
    assert_eq!(log, ["join sr-key dep-1,dep-2", "edit dep-2 http://c:9000", "remove site2 false"]);
}

#[tokio::test]
async fn a_backend_error_is_the_status_of_the_reply() {
    let fake = Fake::default();
    let error = client(&fake, KEY, SECRET).remove_peer(pb::RemoveRequest::default()).await.unwrap_err();
    assert_eq!((error.code(), error.message()), (Code::InvalidArgument, "nothing to remove"));
}

#[tokio::test]
async fn documents_and_streams_pass_through() {
    let fake = Fake::default();
    let mut rpc = client(&fake, KEY, SECRET);
    let doc = rpc.meta_info(pb::MetaInfoRequest::default()).await.unwrap().into_inner();
    assert_eq!(&doc.json[..], b"{\"enabled\":true}");
    let reply = rpc.iam_revisions(pb::IamRevisionsRequest { batch_json: bytes_of(b"{}") }).await.unwrap().into_inner();
    assert_eq!((reply.version, reply.errors), (1, vec!["item 0: refused".to_string()]));
    let chunks = futures::stream::iter(vec![pb::Chunk { data: bytes_of(&[7; 1000]) }, pb::Chunk { data: bytes_of(&[7; 24]) }]);
    rpc.dev_null(chunks).await.unwrap();
    assert_eq!(fake.log.lock().unwrap().last().unwrap(), "devnull 1024");
}

#[tokio::test]
async fn a_wrong_secret_is_rejected() {
    let fake = Fake::default();
    let error = client(&fake, KEY, "not-the-secret").info(pb::Empty {}).await.unwrap_err();
    assert_eq!((error.code(), error.message()), (Code::Unauthenticated, "bad token"));
}

#[tokio::test]
async fn an_unknown_account_and_a_missing_permission_are_rejected() {
    let fake = Fake::default();
    let error = client(&fake, "nobody", SECRET).info(pb::Empty {}).await.unwrap_err();
    assert_eq!(error.code(), Code::Unauthenticated);
    let mut reader = client(&fake, "reader", "reader-secret");
    reader.info(pb::Empty {}).await.unwrap();
    let error = reader.remove_peer(pb::RemoveRequest { remove_all: true, ..Default::default() }).await.unwrap_err();
    assert_eq!(error.code(), Code::Unauthenticated);
    assert!(fake.log.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_token_of_another_call_does_not_open_this_one() {
    let fake = Fake::default();
    let request = signed_request(pb::Empty {}, KEY, SECRET, &format!("{SERVICE_PREFIX}Info"), now_nanos());
    let error = unsigned(&fake).idp_settings(request).await.unwrap_err();
    assert_eq!((error.code(), error.message()), (Code::Unauthenticated, "bad token"));
}

#[tokio::test]
async fn a_skewed_time_is_rejected_and_the_edge_is_accepted() {
    let minute = 60_000_000_000_i64;
    let fake = Fake::default();
    let path = format!("{SERVICE_PREFIX}Info");
    for late in [now_nanos() - 16 * minute, now_nanos() + 16 * minute] {
        let error = unsigned(&fake).info(signed_request(pb::Empty {}, KEY, SECRET, &path, late)).await.unwrap_err();
        assert_eq!(error.code(), Code::Unauthenticated, "{late}");
        assert!(error.message().contains("too far"), "{}", error.message());
    }
    let ok = unsigned(&fake).info(signed_request(pb::Empty {}, KEY, SECRET, &path, now_nanos() - 14 * minute)).await;
    assert!(ok.is_ok(), "{ok:?}");
}

#[tokio::test]
async fn a_call_without_a_token_is_rejected() {
    let fake = Fake::default();
    let error = unsigned(&fake).info(pb::Empty {}).await.unwrap_err();
    assert_eq!((error.code(), error.message()), (Code::Unauthenticated, "missing x-site-key"));
}
