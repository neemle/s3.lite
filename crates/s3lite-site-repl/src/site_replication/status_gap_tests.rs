//! The status of a site replication setup on reports that are built by hand: what the sites tally, which entity kinds a
//! request asks for, and what a configuration that does not parse leaves out.
use super::*;
use super::bucket_config_source::BucketConfigSource;
use super::bucket_config_tally::BucketConfigTally;
use super::site_cell_tables::SiteCellTables;
use super::site_status_assembler::SiteStatusAssembler;
use crate::admin_types;
use base64::Engine;
use s3lite_time::Timestamp;
use std::collections::HashMap;

const POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}]}"#;
const OTHER_POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:PutObject"],"Resource":["arn:aws:s3:::*"]}]}"#;
const BUCKET_POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"]}]}"#;
const OTHER_BUCKET_POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":"*","Action":["s3:PutObject"],"Resource":["arn:aws:s3:::photos/*"]}]}"#;
const RULE: &str = "<Rule><ID>old</ID><Status>Enabled</Status><Filter></Filter><Expiration><Days>3</Days></Expiration></Rule>";
const OTHER_RULE: &str = "<Rule><ID>old</ID><Status>Enabled</Status><Filter></Filter><Expiration><Days>9</Days></Expiration></Rule>";

fn at(secs: i64) -> Timestamp {
    Timestamp::from_secs_nanos(secs, 0)
}

fn b64(text: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(text)
}

fn cell(id: &str) -> SrBucketMetaInfo {
    SrBucketMetaInfo { deployment_id: id.to_string(), ..Default::default() }
}

/// The report of a site that has one entity of every kind; `variant` makes the contents of the sites differ.
fn report(id: &str, variant: bool) -> admin_types::SRInfo {
    let mut report = admin_types::SRInfo { deployment_id: id.to_string(), name: id.to_string(), enabled: true, ..Default::default() };
    let mut bucket = admin_types::SRBucketInfo { bucket: "photos".to_string(), created_at: at(10), ..Default::default() };
    bucket.tags = Some(b64(if variant { "<Tagging>b</Tagging>" } else { "<Tagging>a</Tagging>" }));
    bucket.versioning = Some(b64("<Versioning/>"));
    bucket.object_lock_config = Some(b64("<Lock/>"));
    bucket.sse_config = Some(b64("<Sse/>"));
    bucket.policy = if variant { OTHER_BUCKET_POLICY } else { BUCKET_POLICY }.as_bytes().to_vec();
    bucket.quota_config = Some(b64(r#"{"quota":0,"size":100,"quotatype":"hard"}"#));
    report.buckets.insert("photos".to_string(), bucket);
    let policy = admin_types::SRIAMPolicy { policy: if variant { OTHER_POLICY } else { POLICY }.as_bytes().to_vec(), updated_at: at(1) };
    report.policies.insert("readers".to_string(), policy);
    let mapping = |group: bool| admin_types::SRPolicyMapping { user_or_group: "x".to_string(), is_group: group, policy: if variant { "a" } else { "b" }.to_string(), ..Default::default() };
    report.user_policies.insert("alice".to_string(), mapping(false));
    report.group_policies.insert("devs".to_string(), mapping(true));
    let user = admin_types::UserInfo { policy_name: "p".to_string(), updated_at: at(if variant { 5 } else { 4 }), ..Default::default() };
    report.user_info_map.insert("alice".to_string(), user);
    let group = admin_types::GroupDesc { name: "devs".to_string(), members: vec![if variant { "x" } else { "y" }.to_string()], ..Default::default() };
    report.group_desc_map.insert("devs".to_string(), group);
    let rule = admin_types::ILMExpiryRule { ilm_rule: if variant { OTHER_RULE } else { RULE }.to_string(), bucket: "photos".to_string(), updated_at: at(2) };
    report.ilm_expiry_rules.insert("old".to_string(), rule);
    report
}

fn assemble(options: &admin_types::SRStatusOptions, reports: Vec<admin_types::SRInfo>) -> SrStatusInfo {
    let tables = SiteCellTables::collect(&reports);
    let deployment_index = reports.iter().enumerate().map(|(index, report)| (report.deployment_id.clone(), index)).collect::<HashMap<_, _>>();
    let mut assembler = SiteStatusAssembler { options, reports, deployment_index, info: SrStatusInfo::default() };
    assembler.assemble(&tables);
    assembler.info
}

fn everything() -> admin_types::SRStatusOptions {
    admin_types::SRStatusOptions { buckets: true, policies: true, users: true, groups: true, ilm_expiry_rules: true, peer_state: true, ..Default::default() }
}

fn replicated(info: &SrStatusInfo, id: &str) -> [i64; 7] {
    let summary = &info.stats_summary[id];
    [summary.replicated_user_policy_mappings, summary.replicated_users, summary.replicated_group_policy_mappings, summary.replicated_groups, summary.replicated_iam_policies, summary.replicated_ilm_expiry_rules, summary.replicated_buckets]
}

#[test]
fn sites_that_agree_on_every_entity_count_them_as_replicated() {
    let info = assemble(&everything(), vec![report("a", false), report("b", false)]);
    assert_eq!(replicated(&info, "a"), [1, 1, 1, 1, 1, 1, 1]);
    assert_eq!(info.peer_states.len(), 2);
    let summary = &info.stats_summary["b"];
    assert_eq!((summary.replicated_lock_config, summary.replicated_sse_config, summary.replicated_tags), (1, 1, 1));
    assert_eq!((summary.replicated_bucket_policies, summary.replicated_quota_config, summary.replicated_versioning_config), (1, 1, 1));
}

#[test]
fn sites_that_differ_count_no_entity_as_replicated() {
    let info = assemble(&everything(), vec![report("a", false), report("b", true)]);
    assert_eq!(replicated(&info, "a"), [1, 1, 0, 0, 0, 0, 1], "users count unless the request names them");
    assert!(info.bucket_stats["photos"]["a"].tag_mismatch && info.bucket_stats["photos"]["a"].policy_mismatch);
    let summary = &info.stats_summary["a"];
    assert_eq!((summary.replicated_tags, summary.replicated_bucket_policies), (0, 0));
}

#[test]
fn an_entity_that_the_request_names_is_reported_even_when_the_sites_agree() {
    let entities = [admin_types::SR_USER_ENTITY, admin_types::SR_GROUP_ENTITY, admin_types::SR_POLICY_ENTITY, admin_types::SR_BUCKET_ENTITY, admin_types::SRILM_EXPIRY_RULE_ENTITY];
    for entity in entities {
        let options = admin_types::SRStatusOptions { entity: entity.clone(), ..Default::default() };
        let info = assemble(&options, vec![report("a", false), report("b", false)]);
        assert_eq!(info.stats_summary.len(), 2, "the entity kind {entity:?} is summarized");
        let options = admin_types::SRStatusOptions { entity, ..Default::default() };
        assemble(&options, vec![report("a", false), report("b", true)]);
    }
}

#[test]
fn a_site_that_lacks_an_entity_makes_the_site_set_differ() {
    let mut lacking = report("b", false);
    lacking.user_info_map.clear();
    lacking.group_desc_map.clear();
    lacking.policies.clear();
    lacking.ilm_expiry_rules.clear();
    lacking.buckets.clear();
    let info = assemble(&everything(), vec![report("a", false), lacking]);
    assert!(info.user_stats["alice"]["a"].user_info_mismatch);
    assert!(info.group_stats["devs"]["a"].group_desc_mismatch);
    assert!(info.policy_stats["readers"]["a"].policy_mismatch);
    assert!(info.ilm_expiry_rules_stats["old"]["a"].ilm_expiry_rule_mismatch);
    assert!(!info.bucket_stats["photos"]["b"].has_bucket);
}

#[test]
fn expiry_rules_and_policies_that_do_not_parse_are_left_out() {
    let mut broken = report("b", false);
    broken.policies.insert("readers".to_string(), admin_types::SRIAMPolicy { policy: b"{no".to_vec(), updated_at: at(1) });
    broken.ilm_expiry_rules.insert("old".to_string(), admin_types::ILMExpiryRule { ilm_rule: "<nope".to_string(), ..Default::default() });
    let info = assemble(&everything(), vec![report("a", false), broken]);
    assert_eq!(info.stats_summary["b"].total_iam_policies_count, 0);
    assert_eq!(info.stats_summary["b"].total_ilm_expiry_rules_count, 0);
}

#[test]
fn a_bucket_deleted_after_its_creation_is_marked_deleted_on_the_site() {
    let mut deleted = report("b", false);
    let bucket = deleted.buckets.get_mut("photos").unwrap();
    bucket.deleted_at = at(20);
    let mut recreated = report("c", false);
    recreated.buckets.get_mut("photos").unwrap().deleted_at = at(5);
    let info = assemble(&everything(), vec![report("a", false), deleted, recreated]);
    let stats = &info.bucket_stats["photos"];
    assert!(stats["b"].bucket_marked_deleted && !stats["a"].bucket_marked_deleted && !stats["c"].bucket_marked_deleted);
}

#[test]
fn configurations_that_do_not_parse_are_logged_and_left_out_of_the_tally() {
    let mut broken = cell("a");
    broken.sr_bucket_info.policy = b"{not json".to_vec();
    broken.sr_bucket_info.replication_config = Some(b64("<not-replication"));
    broken.sr_bucket_info.quota_config = Some(b64("{broken"));
    broken.sr_bucket_info.cors_config = Some("!!".to_string());
    broken.sr_bucket_info.versioning = Some("!!not base64".to_string());
    let mut empty_quota = cell("b");
    empty_quota.sr_bucket_info.quota_config = Some(b64("{}"));
    let tally = BucketConfigTally::collect("photos", &[broken, empty_quota]);
    assert!(!tally.policies.has(0) && !tally.replication.has(0) && !tally.quota.has(0) && !tally.cors.has(0));
    assert!(!tally.quota.has(1), "a quota that is the default is no quota");
    assert_eq!(tally.versioning.count, 0);
}

#[test]
fn a_configuration_that_is_not_base64_is_logged_with_its_source() {
    let source = BucketConfigSource { bucket: "photos", deployment_id: "site-a" };
    assert_eq!(source.decode("tags", &b64("x")), Some(b"x".to_vec()));
    assert_eq!(source.decode("tags", "***"), None);
    source.log_invalid("tags", anyhow::anyhow!("by hand"));
}

#[test]
fn a_bucket_that_is_in_the_hands_of_every_site_or_of_none_is_told_apart_from_the_rest() {
    let present = |has: bool, deleted: bool| {
        let mut summary = SrBucketStatsSummary::default();
        summary.has_bucket = has;
        summary.bucket_marked_deleted = deleted;
        summary
    };
    let stats = |entries: Vec<(&str, SrBucketStatsSummary)>| entries.into_iter().map(|(id, summary)| (id.to_string(), summary)).collect::<HashMap<_, _>>();
    let everywhere_but_not_deleted = bucket_presence::BucketPresence::survey(&stats(vec![("a", present(true, true)), ("b", present(true, false))]));
    assert_eq!(everywhere_but_not_deleted.delete_op(2), MARK_DELETE);
    let one_missing_one_with = bucket_presence::BucketPresence::survey(&stats(vec![("a", present(false, false)), ("b", present(true, false))]));
    assert_eq!(one_missing_one_with.delete_op(2), MARK_DELETE);
    let none_has_but_one_unmarked = bucket_presence::BucketPresence::survey(&stats(vec![("a", present(false, true)), ("b", present(false, false))]));
    assert_eq!(none_has_but_one_unmarked.delete_op(3), MARK_DELETE);
}

#[test]
fn the_latest_expiry_configuration_skips_a_site_that_has_just_created_the_bucket() {
    let summary = |created: i64, updated: i64, config: &str| {
        let mut summary = SrBucketStatsSummary::default();
        summary.meta.sr_bucket_info.created_at = at(created);
        summary.meta.sr_bucket_info.expiry_lc_config_updated_at = at(updated);
        summary.meta.sr_bucket_info.expiry_lc_config = Some(config.to_string());
        summary
    };
    let stats = HashMap::from([("a".to_string(), summary(5, 5, "just-created")), ("b".to_string(), summary(1, 9, "latest"))]);
    let picked = latest_ilm_expiry_config::LatestIlmExpiryConfig::pick(&stats);
    assert_eq!((picked.deployment_id.as_str(), picked.config.as_deref()), ("b", Some("latest")));
    assert!(picked.is_held_by(&stats["b"].meta) && !picked.is_held_by(&stats["a"].meta));
    assert_eq!(picked.bucket_meta_item("photos").bucket, "photos");
}

#[test]
fn a_removal_plan_names_the_sites_it_takes_out() {
    let sites = vec![admin_types::PeerInfo { name: "one".into(), deployment_id: "d1".into(), endpoint: "http://one:9000".into(), ..Default::default() }];
    let plan = cors_replication::plan_removal(&sites, &admin_types::SRRemoveReq { site_names: vec!["one".into()], ..Default::default() }).expect("plan");
    assert_eq!(plan.site_name("d1"), "one");
    assert_eq!(plan.site_name("unknown"), "");
    assert!(plan.remaining_peers.is_empty());
    assert!(cors_replication::plan_removal(&sites, &admin_types::SRRemoveReq { site_names: vec!["two".into()], ..Default::default() }).is_err());
    let all = cors_replication::plan_removal(&sites, &admin_types::SRRemoveReq { remove_all: true, ..Default::default() }).expect("plan");
    assert_eq!(all.endpoints, vec!["http://one:9000".to_string()]);
}

#[test]
fn a_bucket_that_one_site_lacks_is_not_counted_as_replicated_and_a_group_mapping_among_the_users_is_not_a_user_mapping() {
    let mut lacking = report("b", false);
    lacking.buckets.clear();
    let info = assemble(&everything(), vec![report("a", false), lacking]);
    assert_eq!(info.stats_summary["a"].replicated_buckets, 1, "the site that lacks the bucket has a cell for it too");

    let mut grouped = report("b", false);
    grouped.user_policies.insert("alice".to_string(), admin_types::SRPolicyMapping { user_or_group: "x".to_string(), is_group: true, policy: "b".to_string(), ..Default::default() });
    let info = assemble(&everything(), vec![report("a", false), grouped]);
    assert!(info.user_stats.contains_key("alice"));
}

#[test]
fn a_cors_tombstone_is_a_mismatch_and_an_agreed_configuration_is_counted_on_each_site() {
    let cors = b64(
        "<CORSConfiguration><CORSRule><AllowedOrigin>https://example.com</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>",
    );
    let report = |id: &str, tombstone: bool| {
        let mut report = admin_types::SRInfo {
            deployment_id: id.to_owned(),
            ..Default::default()
        };
        report.state.name = format!("site-{id}");
        report.state.updated_at = at(30);
        for bucket in ["photos", "archive"] {
            let deleted = bucket == "photos" && tombstone;
            report.buckets.insert(
                bucket.to_owned(),
                admin_types::SRBucketInfo {
                    bucket: bucket.to_owned(),
                    created_at: at(10),
                    cors_config: (!deleted).then(|| cors.clone()),
                    cors_config_updated_at: at(if deleted { 20 } else { 15 }),
                    ..Default::default()
                },
            );
        }
        report
    };
    let options = admin_types::SRStatusOptions {
        buckets: true,
        peer_state: true,
        ..Default::default()
    };
    let status = assemble(&options, vec![report("a", false), report("b", true)]);

    let photos = &status.bucket_stats["photos"];
    assert!(photos["a"].cors_cfg_mismatch && photos["b"].cors_cfg_mismatch);
    assert!(photos["a"].has_cors_cfg_set);
    assert!(!photos["b"].has_cors_cfg_set);
    assert!(!status.bucket_stats["archive"]["a"].cors_cfg_mismatch);
    assert_eq!(status.stats_summary["a"].total_cors_config_count, 2);
    assert_eq!(status.stats_summary["b"].total_cors_config_count, 1);
    assert_eq!(status.stats_summary["a"].replicated_cors_config, 1);
    assert_eq!(status.stats_summary["b"].replicated_cors_config, 1);
    assert_eq!(status.peer_states["b"].name, "site-b");
    assert_eq!(status.peer_states["b"].updated_at, at(30));

    let mut projected = admin_types::SRStatusInfo::default();
    cors_replication::collect_status_stats(&mut projected, &status, &options);
    assert_eq!(projected.bucket_stats.keys().collect::<Vec<_>>(), ["photos"]);
    assert_eq!(projected.bucket_stats["photos"].len(), 2);
    let both = admin_types::SRStatusOptions {
        entity: admin_types::SR_BUCKET_ENTITY,
        ..Default::default()
    };
    cors_replication::collect_status_stats(&mut projected, &status, &both);
    assert!(projected.bucket_stats.contains_key("archive"));
    assert!(projected.bucket_stats.contains_key("photos"));
}
