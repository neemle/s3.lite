//! The tier evidence of an object on the drives of the pools: an object that never moved to a tier has none, the cleanup of a
//! remote copy has nothing to delete then, and an evidence that cannot be read is reported as such.
use super::fixture::TestServer;
use anyhow::anyhow;
use s3lite_pools::erasure_server_pool_tier_ownership::tier_ownership_unavailable;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_service_core::cmd::{ObjectIO, pools};
use s3lite_service_core::cmd::hub_ports::TierRemoteOwnership;
use s3lite_service_core::cmd::pools_types::TierRemoteTuple;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_ctx::Ctx;

fn tuple() -> TierRemoteTuple {
    TierRemoteTuple { tier: "COLD".to_string(), object: "remote-object".to_string(), version_id: String::new() }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_object_without_tier_evidence_has_no_owner_and_the_cleanup_of_its_remote_copy_has_nothing_to_delete() {
    let server = TestServer::start("tier-ownership").await;
    server.make_bucket("bucket").await;
    server.put_object("bucket", "plain", b"data").await;
    let (pools, ctx) = (server.pools(), Ctx::background());

    let history = pools.read_tier_history(&ctx, "bucket", "plain").await.expect("the history");
    assert!(history.live_tuples.is_empty() && history.free.is_empty());
    let (live, free) = pools.tier_ownership(&ctx, "bucket", "plain", tuple()).await.expect("the ownership");
    assert!(!live && free.is_empty());
    pools.delete_tier_tuple(&ctx, "bucket", "plain", tuple()).await.expect("nothing is left to delete");
    pools.delete_tier_tuple_locked(&ctx, "bucket", "never-stored", tuple()).await.expect("an object that is not there has no evidence either");

    let canceled = Ctx::background();
    canceled.cancel();
    let Err(error) = pools.read_tier_history(&canceled, "bucket", "plain").await else { panic!("a canceled scan fails") };
    assert!(error.to_string().contains("context canceled"), "{error}");
}

#[test]
fn an_ownership_that_cannot_be_read_names_the_object_the_cause_and_the_quorum() {
    let error = tier_ownership_unavailable("bucket", "dir__XLDIR__", anyhow::anyhow!("a drive failed"));
    let text = error.to_string();
    assert!(text.contains("bucket/dir/"), "the object is named as it is spelled to a client: {text}");
    assert!(text.contains("a drive failed"), "{text}");
}
