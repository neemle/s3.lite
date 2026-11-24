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
    fill_expiry_lifecycle(&mut report, &metadata).expect("no lifecycle");
    assert!(report.expiry_lc_config.is_none());
    let mut config = lifecycle_of(&[EXPIRING, TRANSITION]);
    metadata.lifecycle_config = Some(std::sync::Arc::new(config.clone()));
    fill_expiry_lifecycle(&mut report, &metadata).expect("without a time");
    assert!(report.expiry_lc_config.is_some() && report.expiry_lc_config_updated_at.is_zero());
    config.expiry_updated_at = Some(at(50));
    metadata.lifecycle_config = Some(std::sync::Arc::new(config));
    fill_expiry_lifecycle(&mut report, &metadata).expect("with a time");
    assert_eq!(report.expiry_lc_config_updated_at, at(50));
    let mut all = HashMap::new();
    collect_expiry_rules(&mut all, "photos", &metadata).expect("rules");
    assert_eq!(all.len(), 1);
    assert_eq!(all["old"].updated_at, at(50));
    assert!(collect_expiry_rules(&mut all, "photos", &BucketMetadata::default()).is_ok());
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
