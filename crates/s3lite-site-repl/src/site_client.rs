//! The client of the site-to-site RPC of site replication (`s3lite-sitepb`): one peer, the typed calls, and the conversions
//! between the replication structs of `admin_types` and the messages of the RPC (used by the server side as well).
use std::collections::HashMap;
use s3lite_admin_types as admin_types;
use s3lite_sitepb::{self as sitepb, pb};
use s3lite_time::Timestamp;
use std::time::Duration;








pub fn time_from_pb(t: Option<pb::Time>) -> Timestamp {
    t.map_or_else(Timestamp::default, |t| Timestamp::from_secs_nanos(t.seconds, i64::from(t.nanos)))
}


pub fn peer_info_from_pb(p: pb::PeerInfo) -> admin_types::PeerInfo {
    let bw = p.default_bandwidth.unwrap_or_default();
    admin_types::PeerInfo {
        endpoint: p.endpoint,
        name: p.name,
        deployment_id: p.deployment_id,
        sync_state: admin_types::SyncStatus::from(p.sync),
        default_bandwidth: admin_types::BucketBandwidth { limit: bw.limit_per_bucket, is_set: bw.is_set, updated_at: time_from_pb(bw.updated_at) },
        replicate_ilm_expiry: p.replicate_ilm_expiry,
    }
}


pub fn peers_from_pb(peers: HashMap<String, pb::PeerInfo>) -> HashMap<String, admin_types::PeerInfo> {
    peers.into_iter().map(|(id, p)| (id, peer_info_from_pb(p))).collect()
}


pub fn join_from_pb(r: pb::JoinRequest) -> admin_types::SRPeerJoinReq {
    admin_types::SRPeerJoinReq {
        svc_acct_access_key: r.svc_acct_access_key,
        svc_acct_secret_key: r.svc_acct_secret_key,
        svc_acct_parent: r.svc_acct_parent,
        peers: peers_from_pb(r.peers),
        updated_at: time_from_pb(r.updated_at),
    }
}


pub fn status_opts_from_pb(o: pb::MetaInfoRequest) -> admin_types::SRStatusOptions {
    admin_types::SRStatusOptions {
        buckets: o.buckets,
        policies: o.policies,
        users: o.users,
        groups: o.groups,
        metrics: o.metrics,
        peer_state: o.peer_state,
        ilm_expiry_rules: o.ilm_expiry_rules,
        show_deleted: o.show_deleted,
        entity: admin_types::SREntityType::from(o.entity),
        entity_value: o.entity_value,
    }
}


#[cfg(test)]
pub mod tests;
