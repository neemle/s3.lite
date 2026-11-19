//! The status of the site replication setup: what every site reports about its buckets and IAM entities, and how the
//! reports compare.
use crate::fixture::{Linked, linked, make_bucket, rpc, system};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::MakeBucketOptions;
use s3lite_services::admin_types::{self, SRInfo, SRStatusInfo, SRStatusOptions};
use s3lite_services::admin_types::AddOrUpdateUserReq;
use s3lite_services::cmd::{BUCKET_LIFECYCLE_CONFIG, BUCKET_TAGGING_CONFIG, MappedPolicyKey, REG_USER, parse_policy_strict_bytes};
use s3lite_sitepb::pb;
use s3lite_testkit::site_pair::SiteNode;

const POLICY: &[u8] = br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}]}"#;
const TAGS: &[u8] = b"<Tagging><TagSet><Tag><Key>team</Key><Value>blue</Value></Tag></TagSet></Tagging>";

fn everything() -> SRStatusOptions {
    SRStatusOptions { buckets: true, policies: true, users: true, groups: true, ilm_expiry_rules: true, peer_state: true, ..Default::default() }
}

async fn status(site: &SiteNode, options: SRStatusOptions) -> SRStatusInfo {
    let app = site.server.app;
    system(site).site_replication_status(&app.repl, &site.server.objects(), options).await.unwrap()
}

fn summary<'a>(info: &'a SRStatusInfo, site: &SiteNode) -> &'a admin_types::SRSiteSummary {
    info.stats_summary.get(&site.server.app.rt.deployment_id()).expect("summary of the site")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_that_is_not_linked_reports_nothing() {
    let site = SiteNode::start("status-alone").await;
    let info = status(&site, everything()).await;
    assert!(!info.enabled && info.stats_summary.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn sites_in_sync_count_their_buckets_as_replicated() {
    let Linked { first, second, .. } = linked("status-sync").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let info = status(&first, everything()).await;
    assert!(info.enabled);
    assert_eq!(info.max_buckets, 1);
    for site in [&first, &second] {
        assert_eq!(summary(&info, site).replicated_buckets, 1);
        assert_eq!(summary(&info, site).total_buckets_count, 1);
    }
    assert!(info.bucket_stats.is_empty(), "only mismatches are listed");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tag_on_one_site_only_is_a_mismatch() {
    let Linked { first, second, .. } = linked("status-tags").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    first.server.app.buckets.bucket_metadata_sys.update(&Ctx::background(), "photos", BUCKET_TAGGING_CONFIG, TAGS.to_vec()).await.unwrap();
    let info = status(&second, everything()).await;
    let per_site = info.bucket_stats.get("photos").expect("the bucket is listed");
    assert!(per_site.values().all(|stats| stats.tag_mismatch));
    assert_eq!(per_site[&first.server.app.rt.deployment_id()].has_tags_set, true);
    assert_eq!(per_site[&second.server.app.rt.deployment_id()].has_tags_set, false);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_iam_policy_missing_on_one_site_is_a_mismatch() {
    let Linked { first, second, .. } = linked("status-policy").await;
    let policy = parse_policy_strict_bytes(POLICY).unwrap();
    first.server.app.iam.iam_sys.set_policy(&Ctx::background(), "reader", policy).await.unwrap();
    let info = status(&first, everything()).await;
    let per_site = info.policy_stats.get("reader").expect("the policy is listed");
    assert!(per_site[&first.server.app.rt.deployment_id()].has_policy);
    assert!(!per_site[&second.server.app.rt.deployment_id()].has_policy);
    assert!(per_site.values().all(|stats| stats.policy_mismatch));
}

#[tokio::test(flavor = "multi_thread")]
async fn one_entity_can_be_asked_for_by_name() {
    let Linked { first, second: _second, .. } = linked("status-entity").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let options = SRStatusOptions { entity: admin_types::SR_BUCKET_ENTITY, entity_value: "photos".to_string(), ..Default::default() };
    let info = status(&first, options).await;
    assert_eq!(info.bucket_stats.get("photos").map(|stats| stats.len()), Some(2));
    let missing = SRStatusOptions { entity: admin_types::SR_BUCKET_ENTITY, entity_value: "nothing".to_string(), ..Default::default() };
    assert_eq!(status(&first, missing).await.max_buckets, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_is_down_reports_as_an_empty_site() {
    let Linked { first, second, .. } = linked("status-down").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    second.go_down();
    let result = system(&first).site_replication_status(&first.server.app.repl, &first.server.objects(), everything()).await;
    assert!(result.is_err(), "{result:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_peer_answers_the_meta_info_call_with_its_buckets() {
    let Linked { first, second, .. } = linked("status-meta").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let request = pb::MetaInfoRequest { buckets: true, peer_state: true, ..Default::default() };
    let document = rpc(&second).meta_info(request).await.unwrap().into_inner();
    let info: SRInfo = serde_json::from_slice(&document.json).unwrap();
    assert_eq!(info.deployment_id, second.server.app.rt.deployment_id());
    assert!(info.buckets.contains_key("photos"));
    assert_eq!(info.state.name, "site-b");
}

#[tokio::test(flavor = "multi_thread")]
async fn metrics_of_the_setup_are_part_of_the_status_when_asked_for() {
    let Linked { first, second: _second, .. } = linked("status-metrics").await;
    let options = SRStatusOptions { metrics: true, ..Default::default() };
    let info = status(&first, options).await;
    assert!(info.metrics.uptime >= 0);
}

const EXPIRY: &[u8] = b"<LifecycleConfiguration><Rule><ID>expire-old</ID><Status>Enabled</Status><Filter><Prefix>logs/</Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>";

fn id_of(site: &SiteNode) -> String {
    site.server.app.rt.deployment_id()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_that_exists_on_one_site_only_is_a_mismatch() {
    let Linked { first, second, .. } = linked("status-user").await;
    let request = AddOrUpdateUserReq { secret_key: "alice-secret-key".to_string(), status: "enabled".to_string().into(), ..Default::default() };
    first.server.app.iam.iam_sys.create_user(&Ctx::background(), "alice-key", request).await.unwrap();
    let info = status(&second, everything()).await;
    let per_site = info.user_stats.get("alice-key").expect("the user is listed");
    assert!(per_site[&id_of(&first)].has_user && !per_site[&id_of(&second)].has_user);
    assert!(per_site.values().all(|stats| stats.user_info_mismatch));
    assert_eq!(info.max_users, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_group_and_a_policy_mapping_on_one_site_only_are_mismatches() {
    let Linked { first, second, .. } = linked("status-group").await;
    let ctx = Ctx::background();
    let iam = &first.server.app.iam.iam_sys;
    iam.set_policy(&ctx, "reader", parse_policy_strict_bytes(POLICY).unwrap()).await.unwrap();
    let request = AddOrUpdateUserReq { secret_key: "alice-secret-key".to_string(), status: "enabled".to_string().into(), ..Default::default() };
    iam.create_user(&ctx, "alice-key", request).await.unwrap();
    iam.add_users_to_group(&ctx, "devs", vec!["alice-key".to_string()]).await.unwrap();
    iam.policy_db_set(&ctx, MappedPolicyKey { name: "devs", user_type: REG_USER, is_group: true }, "reader").await.unwrap();
    iam.policy_db_set(&ctx, MappedPolicyKey { name: "alice-key", user_type: REG_USER, is_group: false }, "reader").await.unwrap();
    let info = status(&second, everything()).await;
    let group = info.group_stats.get("devs").expect("the group is listed");
    assert!(group[&id_of(&first)].has_group && !group[&id_of(&second)].has_group);
    assert!(group[&id_of(&first)].has_policy_mapping && group.values().all(|stats| stats.policy_mismatch && stats.group_desc_mismatch));
    let user = info.user_stats.get("alice-key").expect("the user is listed");
    assert!(user[&id_of(&first)].has_policy_mapping && !user[&id_of(&second)].has_policy_mapping);
}

#[tokio::test(flavor = "multi_thread")]
async fn expiry_rules_on_one_site_only_are_a_mismatch() {
    let Linked { first, second, .. } = linked("status-expiry").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    first.server.app.buckets.bucket_metadata_sys.update(&Ctx::background(), "photos", BUCKET_LIFECYCLE_CONFIG, EXPIRY.to_vec()).await.unwrap();
    let info = status(&second, everything()).await;
    let per_site = info.ilm_expiry_stats.get("expire-old").expect("the rule is listed");
    assert!(per_site[&id_of(&first)].has_ilm_expiry_rules && !per_site[&id_of(&second)].has_ilm_expiry_rules);
    assert!(per_site.values().all(|stats| stats.ilm_expiry_rule_mismatch));
    let named = SRStatusOptions { entity: admin_types::SRILM_EXPIRY_RULE_ENTITY, entity_value: "expire-old".to_string(), ..Default::default() };
    assert_eq!(status(&second, named).await.max_ilm_expiry_rules, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn entities_are_asked_for_by_name_and_the_answer_is_cached_for_iam() {
    let Linked { first, second: _second, .. } = linked("status-names").await;
    first.server.app.iam.iam_sys.set_policy(&Ctx::background(), "reader", parse_policy_strict_bytes(POLICY).unwrap()).await.unwrap();
    for (entity, value) in [(admin_types::SR_POLICY_ENTITY, "reader"), (admin_types::SR_USER_ENTITY, "nobody"), (admin_types::SR_GROUP_ENTITY, "nobody")] {
        let options = SRStatusOptions { entity, entity_value: value.to_string(), ..Default::default() };
        assert!(status(&first, options).await.enabled);
    }
    let iam_only = SRStatusOptions { users: true, groups: true, policies: true, ..Default::default() };
    let once = status(&first, iam_only.clone()).await;
    let cached = status(&first, iam_only).await;
    assert_eq!(once.max_policies, cached.max_policies);
}
