//! The verdicts on what the sites hold (quotas, bucket policies, replication rules, expiry rules), one operand at a time.
use super::*;
use super::replicated_expiry::{bucket_stat_needs_report, bucket_is_live, collect_expiry_rules, encoded_config, fill_expiry_lifecycle};
use crate::admin_types;
use crate::internal::bucket::lifecycle;
use crate::internal::bucket::replication as sreplication;
use crate::pkg::policy;
use crate::{BucketInfo, BucketMetadata};
use s3lite_time::Timestamp;
use std::collections::HashMap;

fn at(secs: i64) -> Timestamp {
    Timestamp::from_secs_nanos(secs, 0)
}

#[test]
fn every_configuration_that_differs_makes_a_bucket_worth_a_report() {
    type Flag = fn(&mut SrBucketStatsSummary);
    let flags: [Flag; 8] = [
        |state| state.tag_mismatch = true,
        |state| state.versioning_config_mismatch = true,
        |state| state.o_lock_config_mismatch = true,
        |state| state.sse_config_mismatch = true,
        |state| state.cors_cfg_mismatch = true,
        |state| state.policy_mismatch = true,
        |state| state.replication_cfg_mismatch = true,
        |state| state.quota_cfg_mismatch = true,
    ];
    assert!(!bucket_stat_needs_report(&SrBucketStatsSummary::default()));
    for flag in flags {
        let mut state = SrBucketStatsSummary::default();
        flag(&mut state);
        assert!(bucket_stat_needs_report(&state));
    }
}

#[test]
fn a_count_that_is_zero_or_the_number_of_sites_is_not_a_partial_replication() {
    let policy_doc = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}]}"#;
    let policy = policy::parse_config(policy_doc.as_bytes()).unwrap();
    assert!(is_iam_policy_replicated(0, 2, &[]));
    assert!(is_iam_policy_replicated(2, 2, &[policy.clone(), policy.clone()]));
    assert!(!is_iam_policy_replicated(1, 2, &[policy]));
    let mapping = admin_types::SRPolicyMapping::default();
    assert!(is_policy_mapping_replicated(0, 2, &[]));
    assert!(is_policy_mapping_replicated(2, 2, &[mapping.clone(), mapping.clone()]));
    assert!(!is_policy_mapping_replicated(1, 2, &[mapping]));
    let user = admin_types::UserInfo::default();
    assert!(is_user_info_replicated(0, 2, &[]));
    assert!(is_user_info_replicated(2, 2, &[user.clone(), user.clone()]));
    assert!(!is_user_info_replicated(1, 2, &[user]));
    let group = admin_types::GroupDesc::default();
    assert!(is_group_desc_replicated(0, 2, &[]));
    assert!(is_group_desc_replicated(2, 2, &[group.clone(), group.clone()]));
    assert!(!is_group_desc_replicated(1, 2, &[group]));
    assert!(is_ilm_exp_rule_replicated(0, 2, &[]));
    assert!(!is_ilm_exp_rule_replicated(1, 2, &[]));
}

fn quota(kind: &str, size: u64, legacy: u64) -> Option<admin_types::BucketQuota> {
    Some(admin_types::BucketQuota { quota: legacy, size, type_: admin_types::QuotaType::from(kind.to_string()), ..Default::default() })
}

#[test]
fn quotas_of_another_size_or_of_a_site_that_has_none_do_not_match() {
    assert!(!is_bkt_quota_cfg_replicated(2, &[quota("fifo", 10, 5), quota("fifo", 11, 5)]), "the size differs");
    assert!(!is_bkt_quota_cfg_replicated(1, &[None, quota("hard", 10, 0)]), "the first site has none and the count is the number of sites");
    assert!(!is_bkt_quota_cfg_replicated(2, &[quota("hard", 10, 0), None]));
}

fn bucket_policy(action: &str) -> policy::BucketPolicy {
    let document = format!(r#"{{"Version":"2012-10-17","Statement":[{{"Effect":"Allow","Principal":"*","Action":["{action}"],"Resource":["arn:aws:s3:::photos/*"]}}]}}"#);
    policy::parse_bucket_policy_config(document.as_bytes(), "photos").unwrap()
}

#[test]
fn bucket_policies_are_replicated_when_none_or_all_sites_hold_the_same_one() {
    assert!(is_bkt_policy_replicated(2, &[None, None]));
    assert!(is_bkt_policy_replicated(2, &[Some(bucket_policy("s3:GetObject")), Some(bucket_policy("s3:GetObject"))]));
}

fn rule(id: &str, status: impl Fn(&mut sreplication::Rule)) -> sreplication::Rule {
    let mut rule = sreplication::Rule { id: id.to_string(), ..Default::default() };
    status(&mut rule);
    rule
}

#[test]
fn a_site_replication_rule_has_the_prefix_and_every_feature_enabled() {
    let disabled = || "Disabled".to_string();
    let rules = vec![
        rule("site-repl-ok", |_| {}),
        rule("elsewhere", |_| {}),
        rule("site-repl-markers", |rule| rule.delete_marker_replication.status = disabled()),
        rule("site-repl-deletes", |rule| rule.delete_replication.status = disabled()),
        rule("site-repl-existing", |rule| rule.existing_object_replication.status = disabled()),
        rule("site-repl-modifications", |rule| rule.source_selection_criteria.replica_modifications.status = disabled()),
    ];
    let config = |rules: &[sreplication::Rule]| Some(sreplication::Config { rules: rules.to_vec(), ..Default::default() });
    assert!(is_bkt_repl_cfg_replicated(2, &[config(&rules[..1]), config(&rules[..1])]));
    for broken in &rules[1..] {
        assert!(!is_bkt_repl_cfg_replicated(2, &[config(&rules[..1]), config(std::slice::from_ref(broken))]), "{}", broken.id);
    }
    assert!(!is_bkt_repl_cfg_replicated(3, &[config(&rules[..1]), config(&rules[..1]), config(&rules[..1])]), "one rule per other site is needed");
    assert!(!is_bkt_repl_cfg_replicated(2, &[None, config(&rules[..1])]), "the first site has none");
}

const EXPIRING: &str = "<Rule><ID>old</ID><Status>Enabled</Status><Filter></Filter><Expiration><Days>3</Days></Expiration></Rule>";
const NONCURRENT: &str = "<Rule><ID>versions</ID><Status>Enabled</Status><Filter></Filter><NoncurrentVersionExpiration><NoncurrentDays>5</NoncurrentDays></NoncurrentVersionExpiration></Rule>";
const TRANSITION: &str = "<Rule><ID>cold</ID><Status>Enabled</Status><Filter></Filter><Transition><Days>1</Days><StorageClass>COLD</StorageClass></Transition></Rule>";

fn lifecycle_of(rules: &[&str]) -> lifecycle::Lifecycle {
    let document = format!("<LifecycleConfiguration>{}</LifecycleConfiguration>", rules.concat());
    lifecycle::Lifecycle::unmarshal_xml_bytes(document.as_bytes()).unwrap()
}

#[test]
fn the_expiry_rules_of_a_lifecycle_are_those_that_expire_the_current_or_the_older_versions() {
    let config = lifecycle_of(&[EXPIRING, NONCURRENT, TRANSITION]);
    assert_eq!(expiry_only_lifecycle(&config).rules.len(), 2);
    let rules = [parse_expiry_rule(EXPIRING).unwrap(), parse_expiry_rule(NONCURRENT).unwrap()];
    assert!(is_ilm_exp_rule_replicated(2, 2, &rules[..1]), "a single rule is the same as itself");
    assert!(!is_ilm_exp_rule_replicated(2, 2, &rules), "two rules that differ");
    assert!(is_ilm_exp_rule_replicated(2, 2, &[rules[0].clone(), rules[0].clone()]));
}

#[test]
fn the_expiry_rules_of_a_bucket_are_reported_with_their_time() {
    let mut metadata = BucketMetadata::default();
    let mut report = admin_types::SRBucketInfo::default();
    fill_expiry_lifecycle(&mut report, &metadata);
    assert!(report.expiry_lc_config.is_none());
    let mut config = lifecycle_of(&[EXPIRING, TRANSITION]);
    metadata.lifecycle_config = Some(std::sync::Arc::new(config.clone()));
    fill_expiry_lifecycle(&mut report, &metadata);
    assert!(report.expiry_lc_config.is_some() && report.expiry_lc_config_updated_at.is_zero());
    config.expiry_updated_at = Some(at(50));
    metadata.lifecycle_config = Some(std::sync::Arc::new(config));
    fill_expiry_lifecycle(&mut report, &metadata);
    assert_eq!(report.expiry_lc_config_updated_at, at(50));
    let mut all = HashMap::new();
    collect_expiry_rules(&mut all, "photos", &metadata);
    assert_eq!(all.len(), 1);
    assert_eq!(all["old"].updated_at, at(50));
    collect_expiry_rules(&mut all, "photos", &BucketMetadata::default());
}

#[test]
fn a_bucket_is_live_when_never_deleted_or_made_again() {
    let info = |created: Option<i64>, deleted: Option<i64>| BucketInfo { created: created.map_or_else(Timestamp::default, at), deleted: deleted.map_or_else(Timestamp::default, at), ..Default::default() };
    assert!(bucket_is_live(&info(Some(1), None)));
    assert!(bucket_is_live(&info(Some(9), Some(5))));
    assert!(!bucket_is_live(&info(Some(5), Some(9))));
    assert!(!bucket_is_live(&info(None, Some(9))));
    assert_eq!(encoded_config(b""), None);
    assert!(encoded_config(b"x").is_some());
}

#[test]
fn expiry_reconciliation_keeps_a_stable_winner_and_emits_the_newest_removal() {
    use super::latest_ilm_expiry_config::LatestIlmExpiryConfig;

    let cell = |created, revised, payload: Option<&str>| {
        let mut summary = SrBucketStatsSummary::default();
        summary.meta.sr_bucket_info.created_at = at(created);
        summary.meta.sr_bucket_info.expiry_lc_config_updated_at = at(revised);
        summary.meta.sr_bucket_info.expiry_lc_config = payload.map(str::to_owned);
        summary
    };
    let mut known = HashMap::from([
        ("b-second".into(), cell(3, 30, Some("Yg=="))),
        ("z-created".into(), cell(80, 80, None)),
        ("a-first".into(), cell(5, 30, Some("YQ=="))),
    ]);
    let chosen = LatestIlmExpiryConfig::pick(&known);
    assert_eq!((chosen.deployment_id.as_str(), chosen.updated_at), ("a-first", at(30)));
    assert_eq!(chosen.config.as_deref(), Some("YQ=="));
    assert!(chosen.is_held_by(&known["a-first"].meta));
    assert!(!chosen.is_held_by(&known["b-second"].meta));
    assert!(!chosen.is_held_by(&known["z-created"].meta));
    let update = chosen.bucket_meta_item("photos");
    assert_eq!(update.type_, "lc-config");
    assert_eq!(update.bucket, "photos");
    assert_eq!(update.expiry_lc_config.as_deref(), Some("YQ=="));
    assert_eq!(update.updated_at, at(30));

    known.insert("b-second".into(), cell(3, 45, None));
    let removed = LatestIlmExpiryConfig::pick(&known);
    assert_eq!(removed.deployment_id, "b-second");
    assert!(!removed.is_held_by(&known["b-second"].meta));
    let update = removed.bucket_meta_item("photos");
    assert_eq!(update.type_, "lc-config");
    assert_eq!(update.bucket, "photos");
    assert_eq!(update.updated_at, at(45));
    assert!(update.expiry_lc_config.is_none());

    let empty = LatestIlmExpiryConfig::pick(&HashMap::new());
    assert!(empty.deployment_id.is_empty() && empty.updated_at.is_zero() && empty.config.is_none());
}

#[test]
fn expiry_replication_options_record_actual_changes_and_report_redundant_requests() {
    use super::replicated_expiry::apply_ilm_expiry_options;

    let mut state = crate::SrState {
        peers: HashMap::from([
            ("north".into(), admin_types::PeerInfo { name: "North".into(), ..Default::default() }),
            ("south".into(), admin_types::PeerInfo { name: "South".into(), ..Default::default() }),
        ]),
        ..Default::default()
    };
    let mut status = String::from("Changed site replication");
    apply_ilm_expiry_options(&mut state, &admin_types::SREditOptions::default(), &mut status).unwrap();
    assert_eq!(status, "Changed site replication");
    assert!(state.peers.values().all(|peer| !peer.replicate_ilm_expiry));

    let enable = admin_types::SREditOptions { enable_ilm_expiry_replication: true, ..Default::default() };
    apply_ilm_expiry_options(&mut state, &enable, &mut status).unwrap();
    assert!(state.peers.values().all(|peer| peer.replicate_ilm_expiry));
    assert_eq!(state.peers["north"].name, "North");
    assert_eq!(status, "Changed site replication\n- replicate-ilm-expiry: true");
    let repeated = apply_ilm_expiry_options(&mut state, &enable, &mut status).unwrap_err();
    assert!(!repeated.success);
    assert_eq!(repeated.status, admin_types::REPLICATE_ADD_STATUS_PARTIAL);
    assert_eq!(repeated.err_detail, "ILM expiry already set to true");

    let disable = admin_types::SREditOptions { disable_ilm_expiry_replication: true, ..Default::default() };
    apply_ilm_expiry_options(&mut state, &disable, &mut status).unwrap();
    assert!(state.peers.values().all(|peer| !peer.replicate_ilm_expiry));
    assert_eq!(status, "Changed site replication\n- replicate-ilm-expiry: true\n- replicate-ilm-expiry: false");
    let repeated = apply_ilm_expiry_options(&mut state, &disable, &mut status).unwrap_err();
    assert_eq!(repeated.err_detail, "ILM expiry already set to false");
    assert!(status.ends_with("- replicate-ilm-expiry: false"));
}

#[test]
fn a_delete_stamp_only_rejects_an_older_or_unstamped_bucket_create() {
    use super::equal_site::is_stale_bucket_create;

    let absent = Timestamp::default();
    assert!(!is_stale_bucket_create(absent, absent));
    assert!(is_stale_bucket_create(absent, at(10)));
    assert!(is_stale_bucket_create(at(0), at(10)));
    assert!(is_stale_bucket_create(at(9), at(10)));
    assert!(!is_stale_bucket_create(at(10), at(10)));
    assert!(!is_stale_bucket_create(at(11), at(10)));
}

#[test]
fn an_expiry_report_keeps_the_revision_and_publishes_only_the_expiry_half_of_mixed_rules() {
    use base64::Engine as _;
    const MIXED: &str = "<Rule><ID>mixed</ID><Status>Enabled</Status><Filter><Prefix>reports/</Prefix></Filter><Expiration><Days>10</Days></Expiration><Transition><Days>2</Days><StorageClass>COLD</StorageClass></Transition></Rule>";
    let mut local = lifecycle_of(&[MIXED, TRANSITION]);
    local.expiry_updated_at = Some(at(50));
    let metadata = BucketMetadata { lifecycle_config: Some(std::sync::Arc::new(local)), ..Default::default() };
    let mut remote = admin_types::SRBucketInfo::default();
    fill_expiry_lifecycle(&mut remote, &metadata);
    assert_eq!(remote.expiry_lc_config_updated_at, at(50));

    let bytes = base64::engine::general_purpose::STANDARD.decode(remote.expiry_lc_config.unwrap()).unwrap();
    let config = lifecycle::Lifecycle::unmarshal_xml_bytes(&bytes).unwrap();
    assert_eq!(config.expiry_updated_at, Some(at(50)));
    assert_eq!(config.rules.len(), 1);
    let projected = &config.rules[0];
    assert_eq!(projected.id, "mixed");
    assert_eq!(projected.get_prefix(), "reports/");
    assert_eq!(projected.expiration.days.0, 10);
    assert!(projected.transition.is_null());

    let original = &metadata.lifecycle_config.as_ref().unwrap().rules[0];
    assert!(!original.transition.is_null());

    let mut all = HashMap::new();
    collect_expiry_rules(&mut all, "photos", &metadata);
    let report = &all["mixed"];
    assert_eq!(report.bucket, "photos");
    assert_eq!(report.updated_at, at(50));
    assert!(parse_expiry_rule(&report.ilm_rule).unwrap().transition.is_null());
    assert!(parse_expiry_rule("").is_err());
    assert!(!all.contains_key("cold"));
}
