//! What this site does when a peer calls it over the site RPC: the admin action each call needs, the status an error of
//! this node becomes in the reply, and the answers of a node whose site replication is not configured and whose server is
//! not started. No peer and no network is involved: the backend is called as the service would call it.
use super::site_rpc_backend::{action_of, status_of, SiteRpc};
use crate::admin_types;
use crate::cmd::AppState;
use crate::pkg::policy;
use s3lite_sitepb::{pb, Perm, SiteBackend};
use s3lite_types::reloc::usage::AdminError;
use tonic::Code;

/// A backend over a state of its own: the site replication system is the one a node starts with, and the infrastructure
/// slots are empty.
fn rpc() -> SiteRpc {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    SiteRpc { app, host: app.host_ports() }
}

/// An error of this node whose admin API class is the given http status.
fn admin_error(status_code: i32) -> anyhow::Error {
    anyhow::Error::new(AdminError { code: "XTestCall".to_string(), message: "the call was refused".to_string(), status_code })
}

#[test]
fn every_perm_needs_the_admin_action_the_admin_api_checked_for_the_same_call() {
    assert_eq!(action_of(Perm::ServerInfo), policy::SERVER_INFO_ADMIN_ACTION, "the identity check of a peer is the server info call");
    assert_eq!(action_of(Perm::Add), policy::SITE_REPLICATION_ADD_ACTION);
    assert_eq!(action_of(Perm::Operation), policy::SITE_REPLICATION_OPERATION_ACTION);
    assert_eq!(action_of(Perm::Remove), policy::SITE_REPLICATION_REMOVE_ACTION);
    assert_eq!(action_of(Perm::Info), policy::SITE_REPLICATION_INFO_ACTION);
}

#[test]
fn the_status_of_a_refused_call_is_the_class_and_the_description_of_its_admin_error() {
    let cases = [(400, Code::InvalidArgument), (401, Code::PermissionDenied), (403, Code::PermissionDenied), (404, Code::NotFound), (409, Code::FailedPrecondition), (412, Code::FailedPrecondition), (429, Code::Unavailable), (503, Code::Unavailable), (501, Code::Unimplemented), (500, Code::Internal)];
    for (status_code, code) in cases {
        let status = status_of(&admin_error(status_code));
        assert_eq!(status.code(), code, "the http status {status_code} of the admin error becomes {code:?} in the rpc reply");
        assert_eq!(status.message(), "the call was refused", "the description of the admin error travels to the peer");
    }
}

#[tokio::test]
async fn a_peer_asking_who_this_node_is_gets_the_deployment_id_of_the_node() {
    let rpc = rpc();
    let reply = rpc.info(pb::Empty::default()).await.expect("the identity of the node is always answerable");
    assert_eq!(reply.deployment_id, rpc.host.node.deployment_id(), "the reply names the deployment this node belongs to");
}

#[tokio::test]
async fn the_secret_of_a_caller_that_is_no_account_of_this_site_is_not_answered() {
    let rpc = rpc();
    assert!(rpc.secret_of("unknown-access-key", Perm::Info).await.is_none(), "there is no account to sign the call of a peer with");
}

#[tokio::test]
async fn a_change_a_peer_asks_of_a_site_that_is_not_configured_is_answered_without_anything_being_changed() {
    let rpc = rpc();
    rpc.join(pb::JoinRequest { svc_acct_access_key: "site-account".to_string(), peers: [( "depl-2".to_string(), pb::PeerInfo { endpoint: "https://site2.example".to_string(), name: "site2".to_string(), ..Default::default() })].into_iter().collect(), ..Default::default() }).await.expect("the join of a node with no site is accepted and does nothing");
    rpc.edit_peer(pb::PeerInfo { endpoint: "https://site2.example".to_string(), deployment_id: "depl-2".to_string(), ..Default::default() }).await.expect("the same for the edit of a peer");
    rpc.edit_state(pb::StateRequest { peers: [("depl-2".to_string(), pb::PeerInfo { name: "site2".to_string(), ..Default::default() })].into_iter().collect(), ..Default::default() }).await.expect("the same for the state of the site");

    let item = pb::Document { json: serde_json::to_vec(&admin_types::SRIAMItem { type_: "add-policy".to_string(), name: "policy".to_string(), ..Default::default() }).expect("the item serializes").into() };
    rpc.replicate_iam_item(item).await.expect("an iam item a peer sends is accepted and not applied");
    let bucket = pb::Document { json: serde_json::to_vec(&admin_types::SRBucketMeta { bucket: "bucket".to_string(), ..Default::default() }).expect("the metadata serializes").into() };
    rpc.replicate_bucket_meta(bucket).await.expect("the same for the metadata of a bucket");

    let document = rpc.idp_settings(pb::Empty::default()).await.expect("the identity providers of this node are always answerable");
    let settings: admin_types::IDPSettings = serde_json::from_slice(&document.json).expect("the reply document is the json of the settings");
    assert!(!settings.ldap.is_ldap_enabled, "a node that is in no site reports no identity provider enabled for the site");
}

#[tokio::test]
async fn a_document_that_is_not_the_item_a_peer_sends_is_the_mistake_of_the_caller() {
    let rpc = rpc();
    let status = rpc.replicate_iam_item(pb::Document { json: b"not an iam item".to_vec().into() }).await.unwrap_err();
    assert_eq!(status.code(), Code::InvalidArgument, "a document that does not decode is refused before anything is applied");
    let status = rpc.replicate_bucket_meta(pb::Document { json: b"not a bucket metadata".to_vec().into() }).await.unwrap_err();
    assert_eq!(status.code(), Code::InvalidArgument);
}

#[tokio::test]
async fn a_call_that_needs_the_object_layer_of_a_server_that_is_not_started_is_unavailable() {
    let rpc = rpc();
    let removed = rpc.remove_peer(pb::RemoveRequest { requesting_deployment_id: "depl-2".to_string(), site_names: vec!["site2".to_string()], remove_all: false }).await.unwrap_err();
    assert_eq!(removed.code(), Code::Unavailable);
    assert_eq!(removed.message(), "the server is not initialized", "the removal of a peer reads the replication metadata of the server");

    let meta = rpc.meta_info(pb::MetaInfoRequest { buckets: true, policies: true, ..Default::default() }).await.unwrap_err();
    assert_eq!((meta.code(), meta.message()), (Code::Unavailable, "the server is not initialized"), "the metadata of this site is read from the server as well");

    let bucket_op = rpc.bucket_op(pb::BucketOpRequest { bucket: "bucket".to_string(), operation: "make-with-versioning".to_string(), versioning_enabled: true, ..Default::default() }).await.unwrap_err();
    assert_eq!((bucket_op.code(), bucket_op.message()), (Code::Unavailable, "the server is not initialized"), "a bucket operation needs the object layer");
}

#[tokio::test]
async fn the_speed_test_of_a_site_that_is_not_configured_reports_the_reason_at_once() {
    let rpc = rpc();
    let reply = rpc.net_perf(pb::NetPerfRequest { duration_nanos: 1 }).await.expect("the test answers with what it measured, which here is nothing");
    assert_eq!(reply.error, "site replication is not configured", "the test cannot run without a site to stream to");
    assert_eq!((reply.tx, reply.rx, reply.total_conn), (0, 0, 0), "no connection was opened and no byte was sent");
    assert_eq!((reply.tx_total_duration_nanos, reply.rx_total_duration_nanos), (0, 0), "the durations are counted in nanoseconds, and none passed");
}

#[tokio::test]
async fn a_peer_status_request_reads_the_local_iam_revision_store() {
    use crate::cmd::iam_directory_tests::TestDirectory;
    use std::sync::Arc;

    let rpc = rpc();
    let directory = Arc::new(TestDirectory::default());
    *rpc.app.cells.rt.local_node_name.write() = "primary-9000".into();
    rpc.app.iam.iam_sys.svc_set(Some(directory.clone()));

    let reply = rpc.iam_revisions(pb::IamRevisionsRequest::default()).await.unwrap();
    assert_eq!(reply.node, "primary-9000");
    assert_eq!(*directory.batches.lock(), [Vec::<u8>::new()]);
}

#[tokio::test]
async fn a_ready_node_without_site_replication_reports_why_metadata_is_unavailable() {
    use crate::cmd::memory_objects_tests::MemoryObjects;
    use std::sync::Arc;

    let rpc = rpc();
    rpc.app.infra.objects.svc_set(Some(Arc::new(MemoryObjects::new("records"))));
    let result = rpc.meta_info(pb::MetaInfoRequest { buckets: true, ..Default::default() }).await.unwrap_err();
    assert!(result.message().contains("site replication is not configured"));
}

struct BenchmarkChunkDecoder;

impl tonic::codec::Decoder for BenchmarkChunkDecoder {
    type Item = pb::Chunk;
    type Error = tonic::Status;

    fn decode(&mut self, body: &mut tonic::codec::DecodeBuf<'_>) -> Result<Option<Self::Item>, Self::Error> {
        use bytes::Buf;
        Ok(Some(pb::Chunk { data: body.copy_to_bytes(body.remaining()) }))
    }
}

fn benchmark_frame(chunk: &[u8]) -> Vec<u8> {
    let mut frame = vec![0];
    frame.extend_from_slice(&u32::try_from(chunk.len()).unwrap().to_be_bytes());
    frame.extend_from_slice(chunk);
    frame
}

#[tokio::test]
async fn site_benchmark_counts_the_bytes_of_each_chunk_and_disconnects_at_end_of_stream() {
    use s3lite_kernel::domain::kernel::roundtrip::full_body;
    use std::sync::atomic::Ordering;

    let rpc = rpc();
    let frames = [benchmark_frame(b"chunk one"), benchmark_frame(b"chunk two")].concat();
    let stream = tonic::Streaming::new_request(BenchmarkChunkDecoder, full_body(frames.into()), None, None);
    rpc.dev_null(stream).await.unwrap();

    let receiver = &rpc.app.infra.site_net_perf_rx;
    assert_eq!(receiver.active_connections(), 0);
    assert_eq!(receiver.rx_sample.load(Ordering::SeqCst), 18);
}

#[tokio::test(start_paused = true)]
async fn site_benchmark_reports_a_broken_stream_and_releases_the_connection() {
    use crate::cmd::GLOBAL_NET_PERF_MIN_DURATION;
    use s3lite_kernel::domain::kernel::roundtrip::async_reader_body;
    use std::sync::atomic::Ordering;
    use std::time::Duration;
    use tokio::io::AsyncWriteExt;

    for delay in [Duration::ZERO, GLOBAL_NET_PERF_MIN_DURATION] {
        let rpc = rpc();
        let (mut sender, receiver) = tokio::io::duplex(128);
        let stream = tonic::Streaming::new_request(BenchmarkChunkDecoder, async_reader_body(receiver), None, None);
        let corrupt = async move {
            sender.write_all(&benchmark_frame(b"complete chunk")).await.unwrap();
            tokio::time::sleep(delay).await;
            let frame = benchmark_frame(b"interrupted chunk");
            sender.write_all(&frame[..frame.len() - 1]).await.unwrap();
        };
        let (result, ()) = tokio::join!(rpc.dev_null(stream), corrupt);

        assert_eq!(result.unwrap_err().code(), Code::Internal);
        let receiver = &rpc.app.infra.site_net_perf_rx;
        assert_eq!(receiver.active_connections(), 0);
        assert_eq!(receiver.rx_sample.load(Ordering::SeqCst), 14);
    }
}
