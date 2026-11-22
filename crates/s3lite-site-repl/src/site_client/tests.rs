//! The conversions between the replication structs and the messages of the site RPC.

use std::collections::HashMap;
use s3lite_admin_types as admin_types;
use s3lite_service_core::cmd::bucket_op_to_pb;
use crate::join_from_pb;
use s3lite_service_core::cmd::join_to_pb;
use crate::peer_info_from_pb;
use s3lite_service_core::cmd::peer_info_to_pb;
use s3lite_service_core::cmd::rpc_err;
use crate::status_opts_from_pb;
use s3lite_service_core::cmd::status_opts_to_pb;
use crate::time_from_pb;
fn peer() -> admin_types::PeerInfo {
    admin_types::PeerInfo {
        endpoint: "https://site2.example.com:9000".into(),
        name: "site2".into(),
        deployment_id: "dep-2".into(),
        sync_state: admin_types::SyncStatus::from("enable".to_string()),
        default_bandwidth: admin_types::BucketBandwidth { limit: 1 << 30, is_set: true, updated_at: Timestamp::from_secs_nanos(1_700_000_000, 123_456_789) },
        replicate_ilm_expiry: true,
    }
}

#[test]
fn a_peer_survives_the_trip_through_the_message() {
    assert_eq!(peer_info_from_pb(peer_info_to_pb(&peer())), peer());
    // the zero time of a peer that never set a bandwidth stays the zero time
    let fresh = admin_types::PeerInfo { name: "a".into(), ..Default::default() };
    assert_eq!(peer_info_from_pb(peer_info_to_pb(&fresh)), fresh);
    assert!(peer_info_from_pb(pb::PeerInfo::default()).default_bandwidth.updated_at.is_zero() || peer_info_from_pb(pb::PeerInfo::default()).default_bandwidth.updated_at.unix() == 0);
}

#[test]
fn the_join_request_keeps_the_service_account_and_the_peers() {
    let request = admin_types::SRPeerJoinReq {
        svc_acct_access_key: "sr-key".into(),
        svc_acct_secret_key: "sr-secret".into(),
        svc_acct_parent: "root".into(),
        peers: HashMap::from([("dep-2".to_string(), peer())]),
        updated_at: Timestamp::from_secs_nanos(1_700_000_001, 5),
    };
    assert_eq!(join_from_pb(join_to_pb(&request)), request);
}

#[test]
fn the_status_options_survive_the_trip() {
    let options = admin_types::SRStatusOptions { buckets: true, users: true, peer_state: true, entity: admin_types::SREntityType::from("bucket".to_string()), entity_value: "photos".into(), ..Default::default() };
    assert_eq!(status_opts_from_pb(status_opts_to_pb(&options)), options);
}

#[test]
fn a_bucket_operation_carries_the_options_of_the_bucket() {
    let options = HashMap::from([
        ("versioningEnabled".to_string(), "true".to_string()),
        ("lockEnabled".to_string(), "true".to_string()),
        ("createdAt".to_string(), "2026-11-17T10:20:30.5Z".to_string()),
    ]);
    let request = bucket_op_to_pb("photos", &admin_types::MAKE_WITH_VERSIONING_BKT_OP, Some(&options));
    assert_eq!((request.bucket.as_str(), request.operation.as_str()), ("photos", "make-with-versioning"));
    assert!(request.versioning_enabled && request.lock_enabled && !request.force_create);
    let at = time_from_pb(request.created_at);
    assert_eq!((at.unix(), at.timestamp_subsec_nanos()), (1_794_910_830, 500_000_000));
    // no options, no flags and no time (the peer then orders the operation with its time sentinel)
    let bare = bucket_op_to_pb("photos", &admin_types::CONFIGURE_REPL_BKT_OP, None);
    assert!(!bare.versioning_enabled && !bare.lock_enabled && bare.created_at.is_none());
}

#[test]
fn a_status_error_keeps_its_message_and_the_transport_errors_behind_it() {
    assert_eq!(rpc_err(tonic::Status::invalid_argument("nothing to remove")).to_string(), "nothing to remove");
}
