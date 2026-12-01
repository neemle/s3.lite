use super::*;
use parking_lot::Mutex;
use s3lite_sitepb::{Perm, SiteBackend};
use std::result::Result;
use tonic::Status;

const ACCESS_KEY: &str = "replication-service";
const SECRET: &str = "replication-test-credential";
const ENDPOINT: &str = "https://west.example.test:9000";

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
enum Write {
    Join(pb::JoinRequest),
    Edit(pb::PeerInfo),
    EditState(pb::StateRequest),
    Remove(pb::RemoveRequest),
    Bucket(pb::BucketOpRequest),
    Metadata(admin_types::SRBucketMeta),
    Chunks(Vec<Bytes>),
}

#[derive(Clone, Default)]
struct Peer {
    writes: Arc<Mutex<Vec<Write>>>,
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

fn peer_client(peer: &Peer) -> SiteClient<sitepb::Signed<tonic::service::Routes>> {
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

#[tokio::test]
async fn site_administration_calls_carry_the_peer_identity_and_bucket_metadata() {
    let peer = Peer::default();
    let client = peer_client(&peer);
    let info = admin_types::PeerInfo {
        endpoint: ENDPOINT.into(),
        deployment_id: "west".into(),
        name: "backup".into(),
        ..Default::default()
    };
    let at = Timestamp::from_secs_nanos(1_700_000_000, 37);
    let peers = HashMap::from([("west".into(), info.clone())]);
    let join = admin_types::SRPeerJoinReq {
        svc_acct_access_key: ACCESS_KEY.into(),
        svc_acct_secret_key: SECRET.into(),
        svc_acct_parent: "root".into(),
        peers: peers.clone(),
        updated_at: at,
    };
    client.join(&join).await.unwrap();
    client.edit_peer(&info).await.unwrap();
    client
        .edit_state(&admin_types::SRStateEditReq { peers, updated_at: at })
        .await
        .unwrap();
    client
        .remove_peer(&admin_types::SRRemoveReq {
            requesting_dep_id: "east".into(),
            site_names: vec!["backup".into()],
            remove_all: false,
        })
        .await
        .unwrap();
    let options = HashMap::from([("forceCreate".into(), "true".into())]);
    client
        .bucket_ops("records", admin_types::MAKE_WITH_VERSIONING_BKT_OP, Some(&options))
        .await
        .unwrap();
    let metadata = admin_types::SRBucketMeta {
        bucket: "records".into(),
        type_: "quota".into(),
        quota: br#"{"size":1024,"type":"hard"}"#.to_vec(),
        updated_at: at,
        ..Default::default()
    };
    client.replicate_bucket_meta(metadata.clone()).await.unwrap();

    let writes = peer.writes.lock();
    let [
        Write::Join(joined),
        Write::Edit(edited),
        Write::EditState(state),
        Write::Remove(remove),
        Write::Bucket(bucket),
        Write::Metadata(copied),
    ] = writes.as_slice()
    else {
        panic!("the calls reached unexpected gRPC methods: {writes:?}");
    };
    assert_eq!(join_from_pb(joined.clone()), join);
    assert_eq!(peer_info_from_pb(edited.clone()), info);
    assert_eq!(state.peers["west"].deployment_id, "west");
    assert_eq!(time_from_pb(state.updated_at), at);
    assert_eq!(remove.requesting_deployment_id, "east");
    assert_eq!(remove.site_names, ["backup"]);
    assert!(!remove.remove_all);
    assert_eq!(
        (bucket.bucket.as_str(), bucket.operation.as_str()),
        ("records", "make-with-versioning")
    );
    assert!(bucket.force_create);
    assert_eq!(*copied, metadata);
}

#[tokio::test]
async fn site_reads_decode_reports_and_propagate_the_peers_diagnostic() {
    let peer = Peer::default();
    let client = peer_client(&peer);
    assert_eq!(client.info().await.unwrap().deployment_id, "west");
    let options = admin_types::SRStatusOptions {
        buckets: true,
        show_deleted: true,
        ..Default::default()
    };
    let report = client.meta_info(&options).await.unwrap();
    assert_eq!(report.name, "west");
    assert!(report.enabled);
    assert_eq!(
        client.idp_settings().await.unwrap(),
        admin_types::IDPSettings::default()
    );
    let revisions = client.iam_revisions(None).await.unwrap();
    assert_eq!((revisions.version, revisions.node.as_str()), (1, "west"));
    assert!(revisions.errors.is_empty());
    let batch = IamRevisionBatch {
        version: IAM_REVISION_PROTOCOL,
        items: vec![IamReplicationItem {
            sriam_item: admin_types::SRIAMItem {
                type_: admin_types::SRIAM_ITEM_POLICY.into(),
                name: "backup-reader".into(),
                updated_at: Timestamp::from_secs_nanos(1_700_000_000, 0),
                ..Default::default()
            },
            ..Default::default()
        }],
    };
    assert_eq!(
        client.iam_revisions(Some(&batch)).await.unwrap().errors,
        ["revision is older than the stored one"]
    );

    let error = client
        .remove_peer(&admin_types::SRRemoveReq::default())
        .await
        .unwrap_err();
    assert_eq!(error.to_string(), "site removal requires a name");
}

#[tokio::test]
async fn site_network_measurement_translates_durations_and_preserves_stream_chunks() {
    let peer = Peer::default();
    let client = peer_client(&peer);
    let report = client.net_perf(Duration::from_secs(2)).await.unwrap();
    assert_eq!((report.endpoint.as_str(), report.total_conn), (ENDPOINT, 4));
    assert_eq!((report.tx, report.tx_total_duration), (128, Duration::from_secs(2)));
    assert_eq!((report.rx, report.rx_total_duration), (64, Duration::from_millis(1250)));
    assert!(report.error.is_empty());

    let transport = sitepb::Signed::new(sitepb::routes(peer.clone()), ACCESS_KEY, "stale-replication-key").unwrap();
    let stale_client = SiteClient { rpc: pb::site_client::SiteClient::new(transport), endpoint: ENDPOINT.into() };
    assert_eq!(stale_client.net_perf(Duration::from_secs(2)).await.unwrap_err().to_string(), "bad token");

    let bytes = [Bytes::from_static(b"first block"), Bytes::from_static(b"last block")];
    client
        .dev_null(futures::stream::iter(bytes.clone().map(|data| pb::Chunk { data })))
        .await
        .unwrap();
    assert_eq!(*peer.writes.lock(), [Write::Chunks(bytes.to_vec())]);
}
