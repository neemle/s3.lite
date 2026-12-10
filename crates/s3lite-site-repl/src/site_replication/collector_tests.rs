//! What a site reports about itself in a status request: its buckets with their configurations, the IAM data and the expiry rules.
use super::world_tests::*;
use crate::internal::bucket::lifecycle::Lifecycle;
use crate::{BucketMetadata, admin_types, time_is_zero};
use base64::Engine as _;
use s3lite_time::Timestamp;
use std::sync::Arc;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_secs_nanos(1_700_000_000 + seconds, 0)
}

fn encoded(document: &[u8]) -> Option<String> {
    Some(base64::engine::general_purpose::STANDARD.encode(document))
}

fn repl_of(world: &World) -> &'static crate::ReplState {
    world.site.deps().repl
}

async fn joined() -> World {
    let world = World::new().await;
    world.join(&[]).await;
    world
}

async fn report(world: &World, options: admin_types::SRStatusOptions) -> crate::prelude::Result<admin_types::SRInfo> {
    world.site.site_replication_meta_info(repl_of(world), &world.layer, options).await
}

fn buckets_only() -> admin_types::SRStatusOptions {
    admin_types::SRStatusOptions { buckets: true, ..Default::default() }
}

fn about(entity: admin_types::SREntityType, value: &str) -> admin_types::SRStatusOptions {
    admin_types::SRStatusOptions { entity, entity_value: value.into(), ..Default::default() }
}

fn stored(bucket: &str) -> BucketMetadata {
    let mut metadata = crate::new_bucket_metadata(bucket);
    metadata.created = at(0);
    metadata
}

fn expiry_lifecycle(rule: &str, days: u32, updated_at: Option<Timestamp>) -> Arc<Lifecycle> {
    let document = format!("<LifecycleConfiguration><Rule><ID>{rule}</ID><Status>Enabled</Status><Filter><Prefix>{rule}/</Prefix></Filter><Expiration><Days>{days}</Days></Expiration></Rule></LifecycleConfiguration>");
    let mut lifecycle = Lifecycle::unmarshal_xml_bytes(document.as_bytes()).unwrap();
    lifecycle.expiry_updated_at = updated_at;
    Arc::new(lifecycle)
}

fn names<Entity>(map: &admin_types::nullable_map::WireMap<String, Entity>) -> Vec<String> {
    let mut names: Vec<String> = map.keys().cloned().collect();
    names.sort();
    names
}

fn everything_iam() -> admin_types::SRStatusOptions {
    admin_types::SRStatusOptions { users: true, groups: true, policies: true, ..Default::default() }
}

/// How many reads of the drives the report survives: the report fails with the faulty drive for every smaller number.
async fn reads_survived(world: &World, options: &admin_types::SRStatusOptions) -> usize {
    for reads in 0..64 {
        world.objects.fail_after("walk", reads);
        let result = report(world, options.clone()).await;
        world.objects.heal("walk");
        match result {
            Ok(_) => return reads,
            Err(error) => assert!(error.to_string().to_lowercase().contains("faulty"), "after {reads} reads: {error}"),
        }
    }
    panic!("the report never succeeded");
}

mod bucket_time_tests;
