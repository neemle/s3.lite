use crate::cmd::*;
use futures::FutureExt;
use crate::cmd::peer_rest_server::handler::Handler;

/// Method suffix, the query keys the call requires, trace name and handler of every HTTP call.
pub(super) const ROUTES: [(&str, &[&str], &str, Handler); 8] = [
    (PEER_REST_METHOD_HEALTH, &[], "peer.Health", |server, request| server.health(request).boxed()),
    (PEER_REST_METHOD_VERIFY_BINARY, &[PEER_RESTURL, PEER_REST_SHA256_SUM, PEER_REST_RELEASE_INFO], "peer.VerifyBinary", |server, request| server.in_place_update(request).boxed()),
    (PEER_REST_METHOD_COMMIT_BINARY, &[], "peer.CommitBinary", |server, request| server.in_place_update(request).boxed()),
    (PEER_REST_METHOD_GET_REPLICATION_MRF, &[PEER_REST_BUCKET], "peer.GetReplicationMRF", |server, request| server.get_replication_mrf(request).boxed()),
    (PEER_REST_METHOD_SPEED_TEST, &[], "peer.SpeedTest", |server, request| server.speed_test(request).boxed()),
    (PEER_REST_METHOD_DRIVE_SPEED_TEST, &[], "peer.DriveSpeedTest", |server, request| server.drive_speed_test(request).boxed()),
    (PEER_REST_METHOD_NETPERF, &[], "peer.Netperf", |server, request| server.net_speed_test(request).boxed()),
    (PEER_REST_METHOD_DEV_NULL, &[], "peer.DevNull", |server, request| server.dev_null(request).boxed()),
];
