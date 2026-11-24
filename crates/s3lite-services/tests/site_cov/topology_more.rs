//! Removing a site from a setup of three that already has buckets: the rules that point to the other site stay.
use crate::fixture::{Linked, add_sites, linked, make_bucket, system};
use s3lite_ports::cmd::MakeBucketOptions;
use s3lite_services::admin_types::{self, SRAddOptions, SRRemoveReq};
use s3lite_testkit::site_pair::{SiteNode, two_sites};

async fn three_sites(tag: &str) -> (SiteNode, SiteNode, SiteNode) {
    let (first, second) = two_sites(tag).await;
    let third = SiteNode::start(&format!("{tag}-c")).await;
    add_sites(&first, &[&first, &second, &third], SRAddOptions::default()).await;
    (first, second, third)
}

async fn rule_destinations(site: &SiteNode, bucket: &str) -> Vec<String> {
    let (config, _) = site.server.app.buckets.bucket_metadata_sys.get_replication_config(&s3lite_ctx::Ctx::background(), bucket).await.unwrap();
    config.rules.iter().map(|rule| rule.destination.bucket.clone()).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_rules_of_a_bucket_to_the_sites_that_stay_are_kept_when_one_site_goes() {
    let (first, second, _third) = three_sites("cov-remove-kept").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    assert_eq!(rule_destinations(&first, "photos").await.len(), 2);
    first.server.make_bucket("raw").await;
    let request = SRRemoveReq { site_names: vec!["site-c".to_string()], ..Default::default() };
    let status = system(&first).remove_peer_cluster(&first.server.app.repl, &first.server.objects(), request).await.unwrap();
    assert_eq!(status.status, admin_types::REPLICATE_REMOVE_STATUS_SUCCESS);
    assert_eq!(rule_destinations(&first, "photos").await.len(), 1, "the rule to site-b stays");
    assert!(system(&second).is_enabled());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_targets_of_an_endpoint_are_removed_again_without_a_fault() {
    let (first, second, _third) = three_sites("cov-remove-again").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let endpoints = vec![second.endpoint()];
    let (repl, objects) = (&first.server.app.repl, first.server.objects());
    system(&first).remove_remote_targets_for_endpoint(repl, &objects, &endpoints, false).await.expect("the rules and targets of site-b are gone");
    system(&first).remove_remote_targets_for_endpoint(repl, &objects, &endpoints, false).await.expect("nothing is left to remove");
    system(&first).remove_remote_targets_for_endpoint(repl, &objects, &[], true).await.expect("every target of this site");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_ports_of_the_system_answer_for_the_setup_the_sites_share() {
    let Linked { first, .. } = linked("cov-ports").await;
    let hub = &first.server.app.repl.site_replication_sys;
    assert_eq!(hub.site_name(), "site-a");
    let (state, enabled) = hub.state_snapshot();
    assert!(enabled && state.peers.len() == 2);
    hub.log_peer_failure("site-b", "an annotation", anyhow::anyhow!("by hand"));
    s3lite_services::cmd::SiteReplicationWiring::set_deps(system(&first), s3lite_services::cmd::SrDeps::of(first.server.app));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_iam_info_of_a_site_is_cached_until_it_is_too_old_and_a_missing_bucket_has_default_metadata() {
    let Linked { first, .. } = linked("cov-iam-cache").await;
    let sys = system(&first);
    assert!(!sys.get_sr_cached_iam_info().1, "nothing cached yet");
    sys.sr_cache_iam_info(admin_types::SRInfo::default());
    assert!(sys.get_sr_cached_iam_info().1);
    sys.iam_meta_cache.write().last_update = s3lite_time::Timestamp::now() - chrono::Duration::days(1);
    assert!(!sys.get_sr_cached_iam_info().1, "the cache is older than the healing interval");
    assert_eq!(sys.bucket_metadata_or_default("ghost").await.unwrap().name, "ghost");
}
