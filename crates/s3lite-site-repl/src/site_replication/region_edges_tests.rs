//! The failures that are left to name: a site whose object layer is gone, payloads of peers that cannot be read, writes the
//! drives refuse, a sync that a peer stops half way, and the sites that cannot be reached while the group heals.
use super::world_tests::peer::PeerState;
use super::world_tests::*;
use crate::{RemoteTargetHealth as _, REG_USER, STS_USER, UNKNOWN_IAM_USER_TYPE, admin_types};
use base64::Engine as _;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::Arc;

fn at(secs: i64) -> Timestamp {
    Timestamp::from_secs_nanos(1_700_000_000 + secs, 0)
}

fn encoded(text: &str) -> Option<String> {
    Some(base64::engine::general_purpose::STANDARD.encode(text))
}

fn repl_of(world: &World) -> &'static crate::ReplState {
    world.site.deps().repl
}

/// A site grouped with a peer, holding the bucket `photos` made at 100 with its metadata stored.
async fn with_bucket() -> (World, Arc<PeerState>) {
    let (world, peer) = world_with_peer().await;
    world.objects.add_bucket("photos", at(100));
    let mut metadata = crate::new_bucket_metadata("photos");
    metadata.created = at(100);
    world.store_bucket_file(&metadata);
    world.meta.store(metadata);
    (world, peer)
}

fn tagging(key: &str) -> String {
    format!("<Tagging><TagSet><Tag><Key>{key}</Key><Value>blue</Value></Tag></TagSet></Tagging>")
}

fn doomed(arn: &str) -> std::collections::HashMap<String, admin_types::BucketTarget> {
    [(arn.to_string(), admin_types::BucketTarget { source_bucket: "photos".into(), target_bucket: "photos".into(), arn: arn.into(), ..Default::default() })].into_iter().collect()
}

fn rule_to(arn: &str, id: &str) -> crate::internal::bucket::replication::Rule {
    crate::internal::bucket::replication::Rule { id: id.into(), destination: crate::internal::bucket::replication::Destination { bucket: arn.into(), arn: arn.into(), ..Default::default() }, ..Default::default() }
}

mod stops_site_tests;
mod site_made_tests;
