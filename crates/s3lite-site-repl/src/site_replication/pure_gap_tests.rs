//! The small decisions of site replication that are made on values: CORS payloads, replication rules, the options an event
//! carries and the way two sites' entities are told apart.
use super::*;
use super::equal_site::{check_cancellable, most_recent_time};
use super::err_sr::{apply_config_updates, apply_cors_update, apply_replication_rule, drop_cors_before_creation, make_bucket_options_map, parse_session_policy, replicated_config_updates};
use crate::admin_types;
use crate::{BUCKET_POLICY_CONFIG, BUCKET_TAGGING_CONFIG, BucketMetadata, MakeBucketOptions, NO_RESYNC, RESYNC_CANCELED, RESYNC_COMPLETED, RESYNC_PENDING, RESYNC_STARTED, SiteResyncStatus};
use crate::s3_client::pkg::replication;
use base64::Engine;
use s3lite_time::Timestamp;
use std::collections::HashMap;

fn at(secs: i64) -> Timestamp {
    Timestamp::from_secs_nanos(secs, 0)
}

fn b64(text: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(text)
}

const CORS: &str = "<CORSConfiguration><CORSRule><AllowedOrigin>https://example.com</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>";

fn info_with_cors(payload: Option<String>, stamp: i64) -> admin_types::SRBucketInfo {
    admin_types::SRBucketInfo { bucket: "photos".into(), cors_config: payload, cors_config_updated_at: if stamp == 0 { Timestamp::default() } else { at(stamp) }, ..Default::default() }
}

fn site_with(info: admin_types::SRBucketInfo) -> SrBucketMetaInfo {
    SrBucketMetaInfo { sr_bucket_info: info, deployment_id: "d".into() }
}

fn spec(id: &str, priority: i32, arn: &str) -> replication::RuleSpec {
    replication::RuleSpec { id: id.into(), priority, destination_arn: arn.into() }
}

fn user(updated: i64, member_of: &[&str]) -> admin_types::UserInfo {
    admin_types::UserInfo { updated_at: at(updated), member_of: member_of.iter().map(|group| (*group).to_string()).collect(), ..Default::default() }
}

fn wired_topology() -> SiteReplicationSys {
    let app = Box::leak(Box::new(crate::AppState::new()));
    app.cells
        .rt
        .deployment_id_ptr
        .store(Some(std::sync::Arc::new("local".to_owned())));
    let system = SiteReplicationSys::default();
    system.set_deps(s3lite_service_core::cmd::SrDeps::of(app));
    system
}

fn named_peer(id: &str, endpoint: &str) -> admin_types::PeerInfo {
    admin_types::PeerInfo {
        deployment_id: id.to_owned(),
        name: format!("site-{id}"),
        endpoint: endpoint.to_owned(),
        ..Default::default()
    }
}

fn joining_peer(id: &str, self_site: bool, empty: bool) -> PeerSiteInfo {
    PeerSiteInfo {
        deployment_id: id.to_owned(),
        self_site,
        empty,
        peer_site: admin_types::PeerSite {
            name: format!("site-{id}"),
            ..Default::default()
        },
    }
}

mod cors_bucket_tests;
mod file_kind_tests;
mod join_endpoint_tests;
