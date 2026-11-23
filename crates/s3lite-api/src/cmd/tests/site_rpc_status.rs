//! The status a failed site RPC call answers with, by the class of the admin API error behind it, and the DevNull stream of the
//! network test of the sites that ends the way a peer ends it: with its data, or by going away early or late.
use super::server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use crate::cmd::api_v1::{SiteRpc, status_of};
use s3lite_rpc_proto::cmd::AuthTokenError;
use s3lite_services::cmd::{DataUsageCacheIO, err_sr_invalid_request};
use s3lite_types::cmd::{
    BucketAlreadyExists, BucketNotFound, InsufficientReadQuorum, NotImplemented,
    PreConditionFailed,
};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use futures::StreamExt;
use s3lite_sitepb::{SiteBackend, pb};
use std::sync::atomic::Ordering;
use std::time::Duration;
use tonic::Code;

#[test]
fn an_error_is_answered_with_the_status_of_its_admin_api_class() {
    let cases: Vec<(&str, anyhow::Error, Code)> = vec![
        ("a bucket that is not there", anyhow::Error::new(BucketNotFound { bucket: "docs".to_string(), ..Default::default() }), Code::NotFound),
        ("an unauthenticated peer", anyhow::Error::new(AuthTokenError::Authentication), Code::PermissionDenied),
        ("a bucket another owner has", anyhow::Error::new(BucketAlreadyExists { bucket: "docs".to_string(), ..Default::default() }), Code::FailedPrecondition),
        ("a failed precondition", anyhow::Error::new(PreConditionFailed {}), Code::FailedPrecondition),
        ("a drive set that cannot be read", anyhow::Error::new(InsufficientReadQuorum::default()), Code::Unavailable),
        ("a call that is not implemented", anyhow::Error::new(NotImplemented::default()), Code::Unimplemented),
        ("a failure of the server", anyhow::anyhow!("the drive broke"), Code::Internal),
        ("a request that is not valid", err_sr_invalid_request(anyhow::anyhow!("not a site")), Code::InvalidArgument),
    ];
    for (what, error, code) in cases {
        assert_eq!(status_of(&error).code(), code, "{what}");
    }
}

fn chunk(size: usize) -> pb::Chunk {
    pb::Chunk { data: vec![7u8; size].into() }
}

/// Waits until no DevNull call is open on the server.
async fn until_no_call_is_open(server: &TestServer) {
    let receiver = &server.app.infra.site_net_perf_rx;
    for _ in 0..200 {
        if receiver.active_connections.load(Ordering::SeqCst) == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the DevNull call is still open");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dev_null_stream_is_counted_and_ends_with_its_peer_early_or_late() {
    let server = TestServer::start_listening("site-dev-null").await;
    let mut rpc = s3lite_sitepb::dial(server.address(), false, None, ROOT_ACCESS_KEY, ROOT_SECRET_KEY).expect("the client of the site");
    // a stream that ends: its bytes are counted, the call is answered
    rpc.dev_null(futures::stream::iter(vec![chunk(1000), chunk(500)])).await.expect("a stream that ends is answered");
    until_no_call_is_open(&server).await;
    assert_eq!(server.app.infra.site_net_perf_rx.rx_sample.load(Ordering::SeqCst), 1500, "what the peer sent before it went");
    // a peer that goes away at once, and one that goes away after the minimum duration of the test: both free the call
    for wait in [Duration::from_millis(300), Duration::from_millis(9500)] {
        let endless = futures::stream::iter(vec![chunk(10)]).chain(futures::stream::pending());
        let abandoned = tokio::time::timeout(wait, rpc.dev_null(endless)).await;
        assert!(abandoned.is_err(), "the call of an endless stream does not end by itself");
        until_no_call_is_open(&server).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_that_has_no_object_layer_yet_answers_that_it_is_unavailable() {
    let server = TestServer::start("site-rpc-no-layer").await;
    let rpc = SiteRpc { host: server.app.host_ports(), app: server.app };
    let saved = server.app.infra.objects.write().take();
    let meta = rpc.meta_info(pb::MetaInfoRequest::default()).await.expect_err("no object layer");
    let removal = rpc.remove_peer(pb::RemoveRequest::default()).await.expect_err("no object layer");
    let bucket = rpc.bucket_op(pb::BucketOpRequest::default()).await.expect_err("no object layer");
    *server.app.infra.objects.write() = saved;
    for status in [meta, removal, bucket] {
        assert_eq!((status.code(), status.message()), (Code::Unavailable, "the server is not initialized"));
    }
}
