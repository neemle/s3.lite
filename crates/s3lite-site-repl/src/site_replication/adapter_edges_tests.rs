//! The site replication system as the other crates hold it: through the traits of the ports, not through its own methods.
use super::world_tests::peer::Call;
use super::world_tests::*;
use crate::{SitePeerCredentialHandlers, SitePeerIamHandlers, SitePeerReplicationOperations, SiteReplicationHealing, admin_types};
use s3lite_ctx::Ctx;
use s3lite_iam::IamStoreSlots as _;
use s3lite_time::Timestamp;

#[tokio::test]
async fn the_healing_the_ports_offer_makes_a_bucket_the_peer_lacks() {
    let (world, peer) = world_with_peer().await;
    world.objects.add_bucket("photos", Timestamp::from_secs_nanos(1_700_000_000, 0));
    let healing: &dyn SiteReplicationHealing = &*world.site;
    healing.heal_buckets(&world.layer).await.unwrap();
    let made: Vec<String> = peer.calls().into_iter().filter_map(|call| if let Call::Bucket(request) = call { Some(format!("{}:{}", request.operation, request.bucket)) } else { None }).collect();
    assert!(!made.is_empty() && made.iter().all(|operation| operation.ends_with(":photos")), "{made:?}");
    assert!(made.iter().any(|operation| operation.starts_with(&admin_types::MAKE_WITH_VERSIONING_BKT_OP.to_string())), "the bucket is made there: {made:?}");
}

#[tokio::test]
async fn the_policy_a_peer_sends_through_the_ports_is_stored() {
    let (world, _peer) = world_with_peer().await;
    let handlers: &dyn SitePeerIamHandlers = &*world.site;
    handlers.peer_add_policy_handler("readers", Some(reader_policy()), Timestamp::now()).await.unwrap();
    let stored = serde_json::to_value(&world.site.deps().iam.store().get_policy_doc("readers").unwrap().policy).unwrap();
    assert_eq!(stored, serde_json::to_value(reader_policy()).unwrap());
}

#[tokio::test]
async fn an_item_is_built_for_replication_and_the_identity_provider_is_described_through_the_ports() {
    let (world, _peer) = world_with_peer().await;
    world.seed_iam().await;
    let credentials: &dyn SitePeerCredentialHandlers = &*world.site;
    let item = admin_types::SRIAMItem { type_: admin_types::SRIAM_ITEM_POLICY.into(), name: "readers".into(), updated_at: Timestamp::now(), ..Default::default() };
    let (built, outcome) = credentials.replication_item(&Ctx::background(), item).await;
    outcome.unwrap();
    assert_eq!((built.sriam_item.type_.as_str(), built.sriam_item.name.as_str()), (admin_types::SRIAM_ITEM_POLICY, "readers"));

    let operations: &dyn SitePeerReplicationOperations = &*world.site;
    let settings = operations.get_idp_settings().await;
    assert!(!settings.ldap.is_ldap_enabled && !settings.open_id.enabled, "no identity provider is configured here");
}
