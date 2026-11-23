//! The calls a peer node makes on this one over the grid: IAM reloads, bucket metadata, drives and buckets. Each refuses a
//! server that has no object layer yet and names the parameter it misses.
use super::server::TestServer;
use crate::cmd::peer_rest_server::PeerRESTServer;
use crate::cmd::rest_kit::trace::named;
use s3lite_rpc_proto::cmd::{
    PEER_REST_GROUP, PEER_REST_POLICY, PEER_REST_USER, PEER_REST_USER_OR_GROUP,
    PEER_REST_USER_TEMP, PEER_REST_USER_TYPE,
};
use s3lite_services::cmd::{AppState, BucketMetadataStore, NotificationRules, RemoteTargetAdministration};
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
use crate::internal::grid;

const NOT_INITIALIZED: &str = "Server not initialized, please try again";

pub(super) fn peer_of(app: &'static AppState) -> PeerRESTServer {
    PeerRESTServer::of(app)
}

pub(super) fn without_object_layer() -> PeerRESTServer {
    peer_of(Box::leak(Box::new(AppState::new())))
}

pub(super) fn parameters(pairs: &[(&str, &str)]) -> grid::MSS {
    let mut parameters = grid::new_mss();
    for (key, value) in pairs {
        parameters.set(key, value);
    }
    parameters
}

pub(super) fn message(error: Option<grid::RemoteErr>) -> String {
    error.map(|error| error.0).unwrap_or_default()
}

#[tokio::test]
async fn every_iam_call_refuses_a_server_without_object_layer() {
    let peer = without_object_layer();
    let mut named = parameters(&[(PEER_REST_POLICY, "p"), (PEER_REST_USER, "u"), (PEER_REST_GROUP, "g"), (PEER_REST_USER_OR_GROUP, "u"), (PEER_REST_USER_TYPE, "0")]);
    let replies = [
        peer.delete_policy_handler(&mut named).await,
        peer.load_policy_handler(&mut named).await,
        peer.load_policy_mapping_handler(&mut named).await,
        peer.delete_service_account_handler(&mut named).await,
        peer.load_service_account_handler(&mut named).await,
        peer.delete_user_handler(&mut named).await,
        peer.load_user_handler(&mut named).await,
        peer.load_group_handler(&mut named).await,
    ];
    for (_, error) in replies {
        assert_eq!(message(error), NOT_INITIALIZED);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn every_iam_call_names_the_parameter_it_misses() {
    let server = TestServer::start("peer-iam").await;
    let peer = peer_of(server.app);
    let mut empty = grid::new_mss();
    assert_eq!(message(peer.delete_policy_handler(&mut empty).await.1), "policyName is missing");
    assert_eq!(message(peer.load_policy_handler(&mut empty).await.1), "policyName is missing");
    assert_eq!(message(peer.load_policy_mapping_handler(&mut empty).await.1), "user-or-group is missing");
    assert_eq!(message(peer.delete_service_account_handler(&mut empty).await.1), "service account name is missing");
    assert_eq!(message(peer.load_service_account_handler(&mut empty).await.1), "service account name is missing");
    assert_eq!(message(peer.delete_user_handler(&mut empty).await.1), "username is missing");
    assert_eq!(message(peer.load_user_handler(&mut empty).await.1), "username is missing");
    assert_eq!(message(peer.load_group_handler(&mut empty).await.1), "group is missing");

    let mut bad_type = parameters(&[(PEER_REST_USER_OR_GROUP, "u"), (PEER_REST_USER_TYPE, "x")]);
    assert!(message(peer.load_policy_mapping_handler(&mut bad_type).await.1).starts_with("user-type `x` is invalid: "));
    let mut bad_temp = parameters(&[(PEER_REST_USER, "u"), (PEER_REST_USER_TEMP, "maybe")]);
    assert!(!message(peer.load_user_handler(&mut bad_temp).await.1).is_empty());
}
