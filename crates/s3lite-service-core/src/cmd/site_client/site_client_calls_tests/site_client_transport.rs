use super::*;

pub(super) const ACCESS_KEY: &str = "replication-service";
pub(super) const SECRET: &str = "replication-test-credential";
pub(super) const ENDPOINT: &str = "https://west.example.test:9000";

#[tokio::test]
async fn clients_keep_the_peer_address_for_plaintext_and_tls_dials() {
    let app = Box::leak(Box::new(AppState::new()));
    let deps = SrDeps::of(app);
    for scheme in ["http", "https"] {
        let client = SiteClient::dial(deps, scheme, "west.example.test:9000", ACCESS_KEY, SECRET).unwrap();
        assert_eq!(client.endpoint(), format!("{scheme}://west.example.test:9000"));
    }
    let invalid = SiteClient::dial(deps, "http", "west.example.test/path", ACCESS_KEY, SECRET)
        .err()
        .unwrap();
    assert!(invalid.to_string().contains("bad peer address"));
}

#[test]
fn a_transport_status_preserves_the_source_of_a_failed_peer_call() {
    let mut status = Status::unavailable("peer is unavailable");
    status.set_source(Arc::new(std::io::Error::new(
        std::io::ErrorKind::ConnectionRefused,
        "connection refused",
    )));
    assert_eq!(rpc_err(status).to_string(), "peer is unavailable: connection refused");
}

#[derive(Debug, PartialEq)]
pub(super) enum Write {
    Join(pb::JoinRequest),
    Edit(pb::PeerInfo),
    EditState(pb::StateRequest),
    Remove(pb::RemoveRequest),
    Bucket(pb::BucketOpRequest),
    Metadata(admin_types::SRBucketMeta),
    Chunks(Vec<Bytes>),
}

#[derive(Clone, Default)]
pub(super) struct Peer {
    pub(super) writes: Arc<Mutex<Vec<Write>>>,
}

#[async_trait::async_trait]
impl SiteBackend for Peer {
    async fn secret_of(&self, key: &str, _: Perm) -> Option<String> {
        (key == ACCESS_KEY).then(|| SECRET.into())
    }

    async fn info(&self, _: pb::Empty) -> Result<pb::InfoReply, Status> {
        Ok(pb::InfoReply {
            deployment_id: "west".into(),
        })
    }

    async fn join(&self, request: pb::JoinRequest) -> Result<(), Status> {
        self.writes.lock().push(Write::Join(request));
        Ok(())
    }

    async fn edit_peer(&self, request: pb::PeerInfo) -> Result<(), Status> {
        self.writes.lock().push(Write::Edit(request));
        Ok(())
    }

    async fn edit_state(&self, request: pb::StateRequest) -> Result<(), Status> {
        self.writes.lock().push(Write::EditState(request));
        Ok(())
    }

    async fn remove_peer(&self, request: pb::RemoveRequest) -> Result<(), Status> {
        if request.site_names.is_empty() && !request.remove_all {
            return Err(Status::invalid_argument("site removal requires a name"));
        }
        self.writes.lock().push(Write::Remove(request));
        Ok(())
    }

    async fn bucket_op(&self, request: pb::BucketOpRequest) -> Result<(), Status> {
        self.writes.lock().push(Write::Bucket(request));
        Ok(())
    }

    async fn replicate_bucket_meta(&self, request: pb::Document) -> Result<(), Status> {
        let bucket = serde_json::from_slice(&request.json).unwrap();
        self.writes.lock().push(Write::Metadata(bucket));
        Ok(())
    }

    async fn replicate_iam_item(&self, _: pb::Document) -> Result<(), Status> {
        unreachable!("IAM revisions have a dedicated call")
    }

    async fn meta_info(&self, request: pb::MetaInfoRequest) -> Result<pb::Document, Status> {
        assert!(request.buckets && request.show_deleted);
        Ok(pb::Document {
            json: Bytes::from_static(br#"{"Name":"west","Enabled":true}"#),
        })
    }

    async fn idp_settings(&self, _: pb::Empty) -> Result<pb::Document, Status> {
        Ok(pb::Document {
            json: serde_json::to_vec(&admin_types::IDPSettings::default()).unwrap().into(),
        })
    }

    async fn iam_revisions(&self, request: pb::IamRevisionsRequest) -> Result<pb::IamRevisionsReply, Status> {
        let mut reply = pb::IamRevisionsReply {
            version: 1,
            node: "west".into(),
            ..Default::default()
        };
        if !request.batch_json.is_empty() {
            let batch: IamRevisionBatch = serde_json::from_slice(&request.batch_json).unwrap();
            assert_eq!(batch.version, IAM_REVISION_PROTOCOL);
            assert_eq!(batch.items[0].name, "backup-reader");
            reply.errors.push("revision is older than the stored one".into());
        }
        Ok(reply)
    }

    async fn net_perf(&self, request: pb::NetPerfRequest) -> Result<pb::NetPerfReply, Status> {
        assert_eq!(request.duration_nanos, 2_000_000_000);
        Ok(pb::NetPerfReply {
            tx: 128,
            tx_total_duration_nanos: 2_000_000_000,
            rx: 64,
            rx_total_duration_nanos: 1_250_000_000,
            total_conn: 4,
            error: String::new(),
        })
    }

    async fn dev_null(&self, mut stream: tonic::Streaming<pb::Chunk>) -> Result<(), Status> {
        let mut chunks = Vec::new();
        while let Some(chunk) = stream.message().await? {
            chunks.push(chunk.data);
        }
        self.writes.lock().push(Write::Chunks(chunks));
        Ok(())
    }
}

pub(super) fn peer_client(peer: &Peer) -> SiteClient<sitepb::Signed<tonic::service::Routes>> {
    let routed = sitepb::routes(peer.clone());
    let transport = sitepb::Signed::new(routed, ACCESS_KEY, SECRET).unwrap();
    SiteClient {
        rpc: pb::site_client::SiteClient::new(transport),
        endpoint: ENDPOINT.into(),
    }
}

#[tokio::test]
async fn a_successful_benchmark_stream_preserves_a_failure_from_another_peer() {
    use crate::cmd::{NetperfReader, perf_dev_null_with};

    let peer = Peer::default();
    let info = admin_types::PeerInfo { name: "west".into(), deployment_id: "west".into(), ..Default::default() };
    let reader = NetperfReader::random();
    reader.eof.cancel();
    let errors = Mutex::new("error with east: connection refused".to_owned());

    perf_dev_null_with(
        &Ctx::background(),
        &info,
        reader,
        &errors,
        std::future::ready(Ok(peer_client(&peer))),
    ).await;

    assert_eq!(*peer.writes.lock(), [Write::Chunks(Vec::new())]);
    assert_eq!(*errors.lock(), "error with east: connection refused");

    let unavailable: anyhow::Result<SiteClient<sitepb::Signed<tonic::service::Routes>>> =
        Err(std::io::Error::from(std::io::ErrorKind::ConnectionRefused).into());
    perf_dev_null_with(
        &Ctx::background(),
        &info,
        NetperfReader::random(),
        &errors,
        std::future::ready(unavailable),
    ).await;
    assert_eq!(*peer.writes.lock(), [Write::Chunks(Vec::new())]);
    assert!(errors.lock().starts_with("error with west: "));
}

#[tokio::test]
async fn cancelling_a_site_benchmark_drops_pending_peer_discovery_without_reporting_a_peer_error() {
    use crate::cmd::{NetperfReader, perf_dev_null_with};

    let info = admin_types::PeerInfo { name: "west".into(), deployment_id: "west".into(), ..Default::default() };
    let reader = NetperfReader::random();
    let errors = Mutex::new(String::new());
    let ctx = Ctx::background().child();
    let discovery: futures::future::BoxFuture<'_, anyhow::Result<SiteClient>> = Box::pin(std::future::pending());
    let mut run = std::pin::pin!(perf_dev_null_with(
        &ctx,
        &info,
        reader.clone(),
        &errors,
        discovery,
    ));
    assert!(futures::poll!(&mut run).is_pending());
    ctx.cancel();
    run.await;

    assert!(errors.lock().is_empty());
    assert_eq!(reader.bytes_sent.load(std::sync::atomic::Ordering::SeqCst), 0);
}
