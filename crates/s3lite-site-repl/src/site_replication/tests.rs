//! The comparisons the status of a site replication setup is made of, on values that are built by hand.
use crate::CORS_REPLICATION_BASELINE;
use crate::CORS_REPLICATION_LIVE;
use crate::CORS_REPLICATION_TOMBSTONE;
use crate::compare_cors_replication_states;
use s3lite_service_core::cmd::enable_peer_bucket_versioning;
use crate::equal_cors_replication_states;
use crate::is_bkt_policy_replicated;
use crate::is_bkt_quota_cfg_replicated;
use crate::is_bkt_repl_cfg_replicated;
use crate::is_group_desc_replicated;
use crate::is_iam_policy_replicated;
use crate::is_ilm_exp_rule_replicated;
use crate::is_policy_mapping_replicated;
use crate::is_replicated;
use crate::is_user_info_replicated;
use crate::new_cors_replication_state;
use crate::parse_expiry_rule;
use s3lite_admin_types as admin_types;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_bucket_rules::internal::bucket::versioning;
use s3lite_bucket_rules::internal::bucket::replication as sreplication;
use s3lite_policy::domain::policy;
use s3lite_s3client::pkg::set;
use s3lite_time::Timestamp;

fn quota(kind: &str, size: u64, legacy: u64) -> admin_types::BucketQuota {
    admin_types::BucketQuota { quota: legacy, size, type_: admin_types::QuotaType::from(kind.to_string()), ..Default::default() }
}

fn hard(size: u64) -> Option<admin_types::BucketQuota> {
    Some(quota("hard", size, 0))
}

fn mapping(name: &str, policy: &str, is_group: bool) -> admin_types::SRPolicyMapping {
    admin_types::SRPolicyMapping { user_or_group: name.to_string(), policy: policy.to_string(), is_group, ..Default::default() }
}

fn bucket_policy(action: &str) -> policy::BucketPolicy {
    let document = format!(r#"{{"Version":"2012-10-17","Statement":[{{"Effect":"Allow","Principal":"*","Action":["{action}"],"Resource":["arn:aws:s3:::photos/*"]}}]}}"#);
    policy::parse_bucket_policy_config(document.as_bytes(), "photos").unwrap()
}

fn values(items: &[&str]) -> set::StringSet {
    let mut set = set::new_string_set();
    for item in items {
        set.add_entry((*item).to_string());
    }
    set
}

#[test]
fn a_value_is_replicated_when_all_sites_have_it_and_agree() {
    assert!(is_replicated(2, 2, &values(&["a"])));
    assert!(is_replicated(0, 2, &values(&[])));
    assert!(!is_replicated(1, 2, &values(&["a"])), "only one of two sites has it");
    assert!(!is_replicated(2, 2, &values(&["a", "b"])), "the sites differ");
}

#[test]
fn quotas_are_replicated_when_every_site_has_the_same_limit() {
    assert!(is_bkt_quota_cfg_replicated(2, &[None, None]), "no quota anywhere");
    assert!(!is_bkt_quota_cfg_replicated(2, &[hard(10), None]), "one site has none");
    assert!(is_bkt_quota_cfg_replicated(2, &[hard(10), hard(10)]));
    assert!(!is_bkt_quota_cfg_replicated(2, &[hard(10), hard(11)]));
    assert!(is_bkt_quota_cfg_replicated(2, &[hard(10), Some(quota("hard", 0, 10))]), "the deprecated field counts as the size");
    assert!(!is_bkt_quota_cfg_replicated(2, &[hard(10), Some(quota("fifo", 10, 0))]), "other kinds of quota differ");
    assert!(is_bkt_quota_cfg_replicated(2, &[Some(quota("fifo", 10, 5)), Some(quota("fifo", 10, 5))]));
    assert!(!is_bkt_quota_cfg_replicated(2, &[Some(quota("fifo", 10, 5)), Some(quota("fifo", 10, 6))]));
    assert!(!is_bkt_quota_cfg_replicated(2, &[None, hard(10)]), "the first site has none");
}

#[test]
fn policy_mappings_are_replicated_when_every_site_maps_the_same_policy() {
    let reader = mapping("alice", "reader", false);
    assert!(is_policy_mapping_replicated(2, 2, &[reader.clone(), reader.clone()]));
    assert!(!is_policy_mapping_replicated(1, 2, &[reader.clone()]));
    assert!(!is_policy_mapping_replicated(2, 2, &[reader.clone(), mapping("alice", "writer", false)]));
    assert!(!is_policy_mapping_replicated(2, 2, &[reader.clone(), mapping("bob", "reader", false)]));
    assert!(!is_policy_mapping_replicated(2, 2, &[reader.clone(), mapping("alice", "reader", true)]));
    assert!(is_policy_mapping_replicated(0, 2, &[]));
}

#[test]
fn iam_policies_are_replicated_when_every_site_has_the_same_document() {
    let read = policy::parse_config(&br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}]}"#[..]).unwrap();
    let write = policy::parse_config(&br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:PutObject"],"Resource":["arn:aws:s3:::*"]}]}"#[..]).unwrap();
    assert!(is_iam_policy_replicated(2, 2, &[read.clone(), read.clone()]));
    assert!(!is_iam_policy_replicated(1, 2, &[read.clone()]));
    assert!(!is_iam_policy_replicated(2, 2, &[read, write]));
}

#[test]
fn users_and_groups_are_replicated_when_the_sites_report_the_same_entity() {
    let user = admin_types::UserInfo { status: "enabled".to_string().into(), policy_name: "reader".to_string(), ..Default::default() };
    let disabled = admin_types::UserInfo { status: "disabled".to_string().into(), ..user.clone() };
    assert!(is_user_info_replicated(2, 2, &[user.clone(), user.clone()]));
    assert!(!is_user_info_replicated(1, 2, &[user.clone()]));
    assert!(!is_user_info_replicated(2, 2, &[user, disabled]));
    let group = admin_types::GroupDesc { name: "devs".to_string(), members: vec!["a".to_string(), "b".to_string()], ..Default::default() };
    let reordered = admin_types::GroupDesc { members: vec!["b".to_string(), "a".to_string()], ..group.clone() };
    let smaller = admin_types::GroupDesc { members: vec!["a".to_string()], ..group.clone() };
    assert!(is_group_desc_replicated(2, 2, &[group.clone(), reordered]));
    assert!(!is_group_desc_replicated(1, 2, &[group.clone()]));
    assert!(!is_group_desc_replicated(2, 2, &[group, smaller]));
}

#[test]
fn bucket_policies_are_replicated_when_every_site_has_the_same_effective_policy() {
    assert!(is_bkt_policy_replicated(2, &[None, None]));
    assert!(!is_bkt_policy_replicated(2, &[Some(bucket_policy("s3:GetObject")), None]));
    assert!(is_bkt_policy_replicated(2, &[Some(bucket_policy("s3:GetObject")), Some(bucket_policy("s3:GetObject"))]));
    assert!(!is_bkt_policy_replicated(2, &[Some(bucket_policy("s3:GetObject")), Some(bucket_policy("s3:PutObject"))]));
}

#[test]
fn replication_configurations_are_replicated_when_every_other_site_has_a_rule_for_it() {
    let rule = |id: &str, deletes: &str| sreplication::Rule {
        id: id.to_string(),
        delete_replication: sreplication::DeleteReplication { status: deletes.to_string() },
        ..Default::default()
    };
    let enabled = |id: &str| rule(id, "Enabled");
    let config = |rules: Vec<sreplication::Rule>| Some(sreplication::Config { rules, ..Default::default() });
    assert!(is_bkt_repl_cfg_replicated(2, &[None, None]));
    assert!(!is_bkt_repl_cfg_replicated(2, &[config(vec![enabled("site-repl-a")]), None]));
    assert!(!is_bkt_repl_cfg_replicated(2, &[config(vec![enabled("other-rule")]), config(vec![enabled("other-rule")])]), "not a site replication rule");
    assert!(!is_bkt_repl_cfg_replicated(2, &[config(vec![enabled("site-repl-a")]), config(vec![enabled("site-repl-a"), enabled("site-repl-b")])]));
    assert!(!is_bkt_repl_cfg_replicated(2, &[config(vec![enabled("site-repl-a")]), config(vec![rule("site-repl-a", "Disabled")])]));
}

#[test]
fn the_state_of_cors_is_ordered_by_time_then_kind_then_content() {
    let at = |secs: i64| Timestamp::from_unix(secs, 0).unwrap();
    let live = |payload: &[u8], secs: i64| new_cors_replication_state(payload, at(secs));
    assert_eq!(new_cors_replication_state(b"", Timestamp::default()).kind, CORS_REPLICATION_BASELINE);
    assert_eq!(live(b"", 5).kind, CORS_REPLICATION_TOMBSTONE);
    assert_eq!(live(b"x", 5).kind, CORS_REPLICATION_LIVE);
    assert_eq!(compare_cors_replication_states(&live(b"x", 5), &live(b"x", 6)), -1);
    assert_eq!(compare_cors_replication_states(&live(b"x", 7), &live(b"x", 6)), 1);
    assert_eq!(compare_cors_replication_states(&live(b"", 5), &live(b"x", 5)), 1, "a tombstone wins over a live document of the same time");
    assert_eq!(compare_cors_replication_states(&live(b"x", 5), &live(b"", 5)), -1);
    assert_eq!(compare_cors_replication_states(&live(b"a", 5), &live(b"b", 5)), -1);
    assert_eq!(compare_cors_replication_states(&live(b"b", 5), &live(b"a", 5)), 1);
}

#[test]
fn the_states_of_cors_are_equal_when_their_time_kind_and_content_are() {
    let at = |secs: i64| Timestamp::from_unix(secs, 0).unwrap();
    let live = |payload: &[u8], secs: i64| new_cors_replication_state(payload, at(secs));
    assert!(equal_cors_replication_states(&live(b"a", 5), &live(b"a", 5)));
    assert!(equal_cors_replication_states(&live(b"", 5), &live(b"", 5)));
    assert!(live(b"x", 5).encoded_payload().is_some() && live(b"", 5).encoded_payload().is_none());
}

const EXPIRY: &[u8] = b"<LifecycleConfiguration><Rule><ID>expire-old</ID><Status>Enabled</Status><Filter><Prefix>logs/</Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>";

fn expiry_rule(id: &str) -> lifecycle::Rule {
    let document = String::from_utf8_lossy(EXPIRY).replace("expire-old", id);
    lifecycle::Lifecycle::unmarshal_xml_bytes(document.as_bytes()).unwrap().rules[0].clone_non_transition()
}

#[test]
fn an_expiry_rule_survives_the_trip_through_its_xml() {
    let xml = lifecycle::xml_marshal(&expiry_rule("expire-old"), "Rule").unwrap();
    assert_eq!(parse_expiry_rule(&xml).unwrap().id, "expire-old");
    assert!(parse_expiry_rule("").is_err(), "no rule at all");
    assert!(parse_expiry_rule("<Rule>").is_err(), "a document that does not parse");
}

#[test]
fn expiry_rules_are_replicated_when_every_site_has_the_same_rule() {
    let rule = expiry_rule("expire-old");
    assert!(is_ilm_exp_rule_replicated(0, 2, &[]));
    assert!(is_ilm_exp_rule_replicated(1, 1, &[rule.clone()]));
    assert!(is_ilm_exp_rule_replicated(2, 2, &[rule.clone(), rule.clone()]));
    assert!(!is_ilm_exp_rule_replicated(1, 2, &[rule.clone()]), "only one site has it");
    assert!(!is_ilm_exp_rule_replicated(2, 2, &[rule, expiry_rule("expire-other")]));
}

fn metadata_with_versioning(document: &[u8]) -> BucketMetadata {
    let mut metadata = new_bucket_metadata("photos");
    metadata.versioning_config_xml = document.to_vec();
    metadata
}

fn is_enabled(metadata: &BucketMetadata) -> bool {
    versioning::parse_config(&mut &metadata.versioning_config_xml[..]).unwrap().enabled()
}

#[test]
fn versioning_is_enabled_whatever_the_bucket_had() {
    let suspended: &[u8] = b"<VersioningConfiguration><Status>Suspended</Status></VersioningConfiguration>";
    let enabled: &[u8] = b"<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>";
    for (document, lock) in [(&b""[..], false), (suspended, false), (suspended, true), (enabled, false), (enabled, true), (&b"<broken"[..], false)] {
        let mut metadata = metadata_with_versioning(document);
        enable_peer_bucket_versioning(&mut metadata, lock).unwrap();
        assert!(is_enabled(&metadata), "{:?} (lock {lock})", String::from_utf8_lossy(document));
    }
}

#[test]
fn enabled_versioning_is_left_alone_and_a_new_bucket_gets_the_creation_time_as_the_time_of_it() {
    let mut metadata = metadata_with_versioning(b"<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>");
    let before = metadata.versioning_config_xml.clone();
    enable_peer_bucket_versioning(&mut metadata, false).unwrap();
    assert_eq!(metadata.versioning_config_xml, before);
    let mut fresh = metadata_with_versioning(b"");
    enable_peer_bucket_versioning(&mut fresh, false).unwrap();
    assert_eq!(fresh.versioning_config_updated_at, fresh.created);
}
