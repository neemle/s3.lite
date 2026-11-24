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

#[test]
fn a_cors_payload_is_checked_before_it_becomes_a_state() {
    assert!(cors_replication_state_from_info(&info_with_cors(Some("***".into()), 5)).is_err(), "not base64");
    assert!(cors_replication_state_from_info(&info_with_cors(Some(b64("<no-cors")), 5)).is_err(), "not a CORS document");
    assert!(cors_replication_state_from_info(&info_with_cors(Some(b64(CORS)), 0)).is_err(), "a live payload needs the time of its source");
    assert_eq!(cors_replication_state_from_info(&info_with_cors(Some(b64(CORS)), 5)).unwrap().kind, CORS_REPLICATION_LIVE);
    assert_eq!(cors_replication_state_from_info(&info_with_cors(None, 5)).unwrap().kind, CORS_REPLICATION_TOMBSTONE);
    assert_eq!(cors_replication_state_from_info(&info_with_cors(None, 0)).unwrap().kind, CORS_REPLICATION_BASELINE);
}

fn site_with(info: admin_types::SRBucketInfo) -> SrBucketMetaInfo {
    SrBucketMetaInfo { sr_bucket_info: info, deployment_id: "d".into() }
}

#[test]
fn sites_are_equal_when_their_cors_states_are_valid_and_the_same() {
    let live = || site_with(info_with_cors(Some(b64(CORS)), 5));
    let invalid = || site_with(info_with_cors(Some("***".into()), 5));
    assert!(are_cors_replication_states_equal(&[]));
    assert!(are_cors_replication_states_equal(&[live(), live()]));
    assert!(!are_cors_replication_states_equal(&[invalid(), live()]), "the first site is invalid");
    assert!(!are_cors_replication_states_equal(&[live(), invalid()]), "a later site is invalid");
    assert!(!are_cors_replication_states_equal(&[live(), site_with(info_with_cors(None, 9))]), "the states differ");
}

#[test]
fn the_latest_cors_config_is_the_newest_live_or_deleted_one_and_ties_go_to_the_larger_id() {
    let summary = |info| SrBucketStatsSummary { meta: site_with(info), ..Default::default() };
    let stats = HashMap::from([
        ("a".to_string(), summary(info_with_cors(Some(b64(CORS)), 5))),
        ("b".to_string(), summary(info_with_cors(Some(b64(CORS)), 5))),
        ("c".to_string(), summary(info_with_cors(Some("***".into()), 5))),
        ("d".to_string(), summary(info_with_cors(None, 0))),
    ]);
    let (id, state, ok) = latest_cors_config(&stats);
    assert!(ok && id == "b" && state.kind == CORS_REPLICATION_LIVE);
    let newer = HashMap::from([("a".to_string(), summary(info_with_cors(Some(b64(CORS)), 5))), ("z".to_string(), summary(info_with_cors(None, 9)))]);
    assert_eq!(latest_cors_config(&newer).0, "z");
    assert!(!latest_cors_config(&HashMap::new()).2);
}

#[test]
fn a_cors_event_is_made_for_a_bucket_whose_cors_was_ever_set() {
    let mut metadata = BucketMetadata::default();
    assert!(!new_bucket_cors_replication_event("photos", &metadata).1);
    metadata.cors_config_xml = CORS.as_bytes().to_vec();
    metadata.cors_config_updated_at = at(7);
    let (event, ok) = new_bucket_cors_replication_event("photos", &metadata);
    assert!(ok && event.bucket == "photos" && event.cors.is_some());
}

#[test]
fn a_local_cors_stamp_is_after_now_the_creation_and_the_current_stamp() {
    let mut metadata = BucketMetadata { created: at(10), ..Default::default() };
    assert_eq!(local_cors_updated_at(&metadata, at(50)), at(50));
    assert!(local_cors_updated_at(&metadata, at(5)) > at(10), "now is before the creation");
    metadata.cors_config_updated_at = at(20);
    assert!(local_cors_updated_at(&metadata, at(15)) > at(20), "the current stamp is the floor");
}

#[test]
fn the_priority_of_a_new_rule_is_ten_past_the_largest() {
    let rule = |priority| replication::Rule { priority, ..Default::default() };
    let config = replication::Config { rules: vec![rule(3), rule(7), rule(5)], ..Default::default() };
    assert_eq!(get_priority_helper(&config), 17);
    assert_eq!(get_priority_helper(&replication::Config::default()), 10);
    let names = |ids: &[&str]| {
        let mut set = crate::s3_client::pkg::set::new_string_set();
        ids.iter().for_each(|id| set.add_entry((*id).to_string()));
        set
    };
    let peers = vec![admin_types::PeerInfo { name: "one".into(), deployment_id: "d1".into(), ..Default::default() }];
    assert_eq!(get_missing_site_names(&names(&["d1", "d2"]), &names(&["d2"]), &peers), vec!["one".to_string()]);
}

fn spec(id: &str, priority: i32, arn: &str) -> replication::RuleSpec {
    replication::RuleSpec { id: id.into(), priority, destination_arn: arn.into() }
}

#[test]
fn a_replication_rule_is_added_edited_or_replaced_when_its_target_changed() {
    let mut config = replication::Config::default();
    apply_replication_rule(&mut config, None, &spec("r1", 1, "arn:one")).expect("added");
    apply_replication_rule(&mut config, Some("arn:one"), &spec("r1", 1, "arn:one")).expect("edited");
    apply_replication_rule(&mut config, Some("arn:one"), &spec("r1", 1, "arn:two")).expect("the only rule is replaced");
    assert_eq!(config.rules.len(), 1);
    apply_replication_rule(&mut config, None, &spec("r2", 2, "arn:three")).expect("a second rule");
    apply_replication_rule(&mut config, Some("arn:old"), &spec("r2", 2, "arn:four")).expect("the stale rule of several is removed");
    assert_eq!(config.rules.len(), 2);
    assert!(apply_replication_rule(&mut config, Some("arn:old"), &spec("absent", 9, "arn:five")).is_err(), "no rule of that id to remove");
}

#[test]
fn the_session_policy_of_a_service_account_is_absent_when_empty_or_null() {
    assert!(parse_session_policy(b"  ").unwrap().is_none());
    assert!(parse_session_policy(b" null ").unwrap().is_none());
    assert!(parse_session_policy(b"{not a policy").is_err());
    let policy = br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}]}"#;
    assert!(parse_session_policy(policy).unwrap().is_some());
}

#[test]
fn a_bucket_event_carries_the_documents_it_replicates() {
    let mut item = admin_types::SRBucketMeta { bucket: "photos".into(), updated_at: at(20), ..Default::default() };
    assert!(replicated_config_updates(&item).unwrap().is_empty());
    item.policy = b"{}".to_vec();
    item.quota = b"{}".to_vec();
    item.versioning = Some(b64("<Versioning/>"));
    item.tags = Some(b64("<Tagging/>"));
    assert_eq!(replicated_config_updates(&item).unwrap().len(), 4);
    item.sse_config = Some("***".into());
    assert!(replicated_config_updates(&item).is_err(), "a payload that is no base64");
}

#[test]
fn the_cors_of_an_event_older_than_the_bucket_is_dropped_and_a_newer_one_is_taken() {
    let mut old = admin_types::SRBucketMeta { updated_at: at(5), cors: Some(b64(CORS)), bucket: "photos".into(), ..Default::default() };
    drop_cors_before_creation(&mut old, at(10));
    assert!(old.cors.is_none());
    drop_cors_before_creation(&mut old, at(10));
    let mut fresh = admin_types::SRBucketMeta { updated_at: at(15), cors: Some(b64(CORS)), ..Default::default() };
    drop_cors_before_creation(&mut fresh, at(10));
    assert!(fresh.cors.is_some());
    let mut metadata = BucketMetadata { created: at(10), ..Default::default() };
    assert!(apply_cors_update(&fresh, &mut metadata, Some(CORS.as_bytes())));
    assert!(!apply_cors_update(&fresh, &mut metadata, Some(CORS.as_bytes())), "the same state is no change");
    assert!(!apply_cors_update(&admin_types::SRBucketMeta::default(), &mut metadata, None), "no CORS in the event");
}

#[test]
fn replicated_documents_older_than_the_bucket_are_skipped_and_broken_ones_refused() {
    let item = admin_types::SRBucketMeta { bucket: "photos".into(), updated_at: at(5), ..Default::default() };
    let mut metadata = BucketMetadata { created: at(10), name: "photos".into(), ..Default::default() };
    let updates = HashMap::from([(BUCKET_TAGGING_CONFIG.to_string(), b"<Tagging/>".to_vec())]);
    assert!(!apply_config_updates(&item, &mut metadata, &updates).unwrap(), "before the creation of the bucket");
    let later = admin_types::SRBucketMeta { updated_at: at(20), ..item };
    let broken = HashMap::from([(BUCKET_POLICY_CONFIG.to_string(), b"{not json".to_vec())]);
    assert!(apply_config_updates(&later, &mut metadata, &broken).is_err());
}

#[test]
fn the_options_of_a_bucket_creation_are_told_to_the_peers() {
    let locked = make_bucket_options_map(&MakeBucketOptions { lock_enabled: true, force_create: true, ..Default::default() });
    assert_eq!(locked.get("lockEnabled").map(String::as_str), Some("true"));
    assert_eq!(locked.get("versioningEnabled").map(String::as_str), Some("true"));
    assert!(locked.contains_key("forceCreate") && locked.contains_key("createdAt"));
    let plain = make_bucket_options_map(&MakeBucketOptions::default());
    assert_eq!(plain.len(), 1);
}

fn user(updated: i64, member_of: &[&str]) -> admin_types::UserInfo {
    admin_types::UserInfo { updated_at: at(updated), member_of: member_of.iter().map(|group| (*group).to_string()).collect(), ..Default::default() }
}

#[test]
fn two_users_are_equal_only_when_every_field_that_a_site_reports_is_equal() {
    let base = user(1, &["g"]);
    assert!(is_user_info_equal(&base, &user(1, &["g"])));
    assert!(!is_user_info_equal(&base, &user(2, &["g"])));
    let mut other = user(1, &["g"]);
    other.policy_name = "p".into();
    assert!(!is_user_info_equal(&base, &other));
    other = user(1, &["g"]);
    other.secret_key = "k".into();
    assert!(!is_user_info_equal(&base, &other));
    other = user(1, &["g"]);
    other.status = admin_types::AccountStatus::from("disabled".to_string());
    assert!(!is_user_info_equal(&base, &other));
    assert!(!is_user_info_equal(&base, &user(1, &["g", "h"])), "another number of groups");
    assert!(!is_user_info_equal(&base, &user(1, &["h"])), "another group");
}

#[test]
fn two_groups_and_two_policy_mappings_are_equal_when_their_fields_are() {
    let group = |name: &str, status: &str, policy: &str, members: &[&str]| admin_types::GroupDesc {
        name: name.into(), status: status.into(), policy: policy.into(), members: members.iter().map(|member| (*member).to_string()).collect(), ..Default::default()
    };
    let base = group("g", "enabled", "p", &["a"]);
    assert!(is_group_desc_equal(&base, &group("g", "enabled", "p", &["a"])));
    assert!(!is_group_desc_equal(&base, &group("h", "enabled", "p", &["a"])));
    assert!(!is_group_desc_equal(&base, &group("g", "disabled", "p", &["a"])));
    assert!(!is_group_desc_equal(&base, &group("g", "enabled", "q", &["a"])));
    assert!(!is_group_desc_equal(&base, &group("g", "enabled", "p", &["a", "b"])));
    assert!(!is_group_desc_equal(&base, &group("g", "enabled", "p", &["b"])));
    let mapping = |name: &str, policy: &str, group: bool| SrPolicyMapping { sr_policy_mapping: admin_types::SRPolicyMapping { user_or_group: name.into(), policy: policy.into(), is_group: group, ..Default::default() }, deployment_id: String::new() };
    assert!(is_policy_mapping_equal(&mapping("a", "p", false), &mapping("a", "p", false)));
    assert!(!is_policy_mapping_equal(&mapping("a", "p", false), &mapping("a", "p", true)));
    assert!(!is_policy_mapping_equal(&mapping("a", "p", false), &mapping("b", "p", false)));
    assert!(!is_policy_mapping_equal(&mapping("a", "p", false), &mapping("a", "q", false)));
}

#[test]
fn the_latest_entity_is_the_one_with_the_latest_stamp_that_is_not_zero() {
    let stats = HashMap::from([("a".to_string(), 5_i64), ("b".to_string(), 9), ("c".to_string(), 0)]);
    let latest = latest_entity(&stats, |stamp| at(*stamp));
    assert_eq!((latest.deployment_id.as_str(), latest.stat), ("b", 9));
    assert_eq!(latest_entity(&HashMap::<String, i64>::new(), |stamp| at(*stamp)).deployment_id, "");
    assert_eq!(most_recent_time(at(5), at(5)), at(5));
}

#[test]
fn a_resync_can_be_canceled_only_while_it_runs() {
    let status = |status| SiteResyncStatus { status, ..Default::default() };
    assert!(check_cancellable(&status(RESYNC_STARTED)).is_ok());
    assert!(check_cancellable(&status(RESYNC_PENDING)).is_ok());
    assert!(check_cancellable(&status(RESYNC_CANCELED)).is_err());
    assert!(check_cancellable(&status(RESYNC_COMPLETED)).is_err());
    assert!(check_cancellable(&status(NO_RESYNC)).is_err());
}

#[test]
fn the_stats_of_a_status_request_keep_the_entities_with_a_mismatch_or_the_one_asked_for() {
    let mut info = admin_types::SRStatusInfo::default();
    info.sites.insert("d1".into(), admin_types::PeerInfo::default());
    let mut sinfo = SrStatusInfo::default();
    let user = SrUserStatsSummary::default();
    sinfo.user_stats.insert("alice".into(), HashMap::from([("d1".to_string(), user)]));
    sinfo.group_stats.insert("devs".into(), HashMap::from([("d1".to_string(), SrGroupStatsSummary::default())]));
    sinfo.policy_stats.insert("p".into(), HashMap::from([("d1".to_string(), SrPolicyStatsSummary::default())]));
    sinfo.ilm_expiry_rules_stats.insert("r".into(), HashMap::from([("d1".to_string(), SrILMExpiryRuleStatsSummary::default())]));
    for entity in [admin_types::SR_USER_ENTITY, admin_types::SR_GROUP_ENTITY, admin_types::SR_POLICY_ENTITY, admin_types::SRILM_EXPIRY_RULE_ENTITY, admin_types::SR_BUCKET_ENTITY] {
        let options = admin_types::SRStatusOptions { entity, ..Default::default() };
        cors_replication::collect_status_stats(&mut info, &sinfo, &options);
    }
    assert_eq!(info.user_stats.len(), 0, "the last request named buckets: nothing else is reported without a mismatch");
    let asked = admin_types::SRStatusOptions { entity: admin_types::SR_USER_ENTITY, ..Default::default() };
    cors_replication::collect_status_stats(&mut info, &sinfo, &asked);
    assert_eq!(info.user_stats.len(), 1);
}

#[test]
fn the_event_of_a_configuration_file_carries_the_payload_under_the_field_of_its_kind_and_a_file_of_no_kind_carries_none() {
    use crate::{BUCKET_VERSIONING_CONFIG, BucketConfigState};
    let state = BucketConfigState { data: b"<VersioningConfiguration/>".to_vec(), at: at(7), ..Default::default() };
    let versioning = crate::new_bucket_config_replication_event("photos", BUCKET_VERSIONING_CONFIG, &state);
    assert_eq!(versioning.type_, admin_types::SR_BUCKET_META_TYPE_VERSION_CONFIG);
    assert_eq!(versioning.versioning, Some(b64("<VersioningConfiguration/>")));
    assert_eq!(versioning.updated_at, at(7));

    let unknown = crate::new_bucket_config_replication_event("photos", "unknown.xml", &state);
    assert!(unknown.type_.is_empty() && unknown.versioning.is_none() && unknown.tags.is_none());
    assert_eq!((unknown.bucket.as_str(), unknown.updated_at), ("photos", at(7)));
}
