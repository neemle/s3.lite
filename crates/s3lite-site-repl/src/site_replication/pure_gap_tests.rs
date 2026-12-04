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
    let older_last = HashMap::from([("a".to_string(), summary(info_with_cors(Some(b64(CORS)), 9))), ("z".to_string(), summary(info_with_cors(Some(b64(CORS)), 5)))]);
    assert_eq!(latest_cors_config(&older_last).0, "a", "a site that comes later in the order of the ids but holds an older state does not take over");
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
fn every_document_of_one_event_is_applied_and_a_change_was_made() {
    use crate::BUCKET_VERSIONING_CONFIG;
    let item = admin_types::SRBucketMeta { bucket: "photos".into(), updated_at: at(20), ..Default::default() };
    let mut metadata = BucketMetadata { created: at(10), name: "photos".into(), ..Default::default() };
    let updates = HashMap::from([
        (BUCKET_VERSIONING_CONFIG.to_string(), b"<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>".to_vec()),
        (BUCKET_TAGGING_CONFIG.to_string(), b"<Tagging><TagSet><Tag><Key>team</Key><Value>blue</Value></Tag></TagSet></Tagging>".to_vec()),
    ]);
    assert!(apply_config_updates(&item, &mut metadata, &updates).unwrap());
    assert!(!metadata.versioning_config_xml.is_empty() && !metadata.tagging_config_xml.is_empty(), "both documents of the event landed");
}

#[test]
fn the_options_of_a_bucket_creation_are_told_to_the_peers() {
    let locked = make_bucket_options_map(&MakeBucketOptions { lock_enabled: true, force_create: true, ..Default::default() });
    assert_eq!(locked.get("lockEnabled").map(String::as_str), Some("true"));
    assert_eq!(locked.get("versioningEnabled").map(String::as_str), Some("true"));
    assert!(locked.contains_key("forceCreate") && locked.contains_key("createdAt"));
    let plain = make_bucket_options_map(&MakeBucketOptions::default());
    assert_eq!(plain.len(), 1);
    let versioned = make_bucket_options_map(&MakeBucketOptions { versioning_enabled: true, ..Default::default() });
    assert_eq!(versioned.get("versioningEnabled").map(String::as_str), Some("true"), "versioning on its own is told to the peers");
    assert!(!versioned.contains_key("lockEnabled"), "versioning alone does not lock the bucket");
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
    let stats = HashMap::from([("a".to_string(), 5_i64), ("b".to_string(), 9), ("c".to_string(), 0), ("d".to_string(), 3), ("e".to_string(), 9)]);
    let stamp = |stamp: &i64| at(*stamp);
    let latest = latest_entity(&stats, stamp);
    assert_eq!((latest.deployment_id.as_str(), latest.stat), ("b", 9), "of sites that updated at the same time the first id is the latest");
    assert_eq!(latest_entity(&HashMap::<String, i64>::new(), stamp).deployment_id, "");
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

fn wired_topology() -> SiteReplicationSys {
    let app = Box::leak(Box::new(crate::AppState::new()));
    app.cells
        .rt
        .deployment_id_ptr
        .store(Some(std::sync::Arc::new("local".to_owned())));
    let system = SiteReplicationSys::default();
    system.set_deps(s3lite_service_core::cmd::SrDeps::of(app));
    system
}

fn named_peer(id: &str, endpoint: &str) -> admin_types::PeerInfo {
    admin_types::PeerInfo {
        deployment_id: id.to_owned(),
        name: format!("site-{id}"),
        endpoint: endpoint.to_owned(),
        ..Default::default()
    }
}

fn joining_peer(id: &str, self_site: bool, empty: bool) -> PeerSiteInfo {
    PeerSiteInfo {
        deployment_id: id.to_owned(),
        self_site,
        empty,
        peer_site: admin_types::PeerSite {
            name: format!("site-{id}"),
            ..Default::default()
        },
    }
}

#[test]
fn a_join_keeps_existing_sites_and_tracks_which_new_site_has_data() {
    let system = wired_topology();
    let current = [named_peer("local", ""), named_peer("known", "")];
    let plan = system
        .plan_join(
            vec![
                joining_peer("known", false, false),
                joining_peer("local", true, false),
                joining_peer("new", false, true),
            ],
            &current,
        )
        .unwrap();
    assert_eq!(plan.local_site().deployment_id, "local");
    assert!(plan.local_has_buckets);
    assert!(plan.non_local_peer_with_buckets.is_empty());
    assert!(plan.current_deployment_ids.includes("known"));
    assert!(!plan.current_deployment_ids.includes("new"));
    assert!(plan.check_data_placement().is_ok());

    let other = system
        .plan_join(
            vec![joining_peer("local", true, true), joining_peer("new", false, false)],
            &[],
        )
        .unwrap();
    assert!(!other.local_has_buckets);
    assert_eq!(other.non_local_peer_with_buckets, "site-new");
    let error = other.check_data_placement().unwrap_err();
    assert!(error.to_string().contains("cluster containing data/buckets: site-new"));
    assert_eq!(
        error.downcast_ref::<crate::SRError>().unwrap().code,
        crate::ERR_SITE_REPLICATION_INVALID_REQUEST
    );

    let two_populated = system
        .plan_join(
            vec![joining_peer("local", true, false), joining_peer("new", false, false)],
            &[],
        )
        .unwrap();
    assert_eq!(
        two_populated.check_data_placement().unwrap_err().to_string(),
        "only one cluster may have data when configuring site replication"
    );
}

#[test]
fn a_join_rejects_duplicate_missing_and_unchanged_topologies() {
    let system = wired_topology();
    let current = [named_peer("local", ""), named_peer("known", "")];
    let cases = [
        (
            vec![joining_peer("local", true, true), joining_peer("local", false, true)],
            &[][..],
            "duplicate sites",
        ),
        (
            vec![joining_peer("new", false, true)],
            &[][..],
            "global deployment ID local mismatch",
        ),
        (
            vec![joining_peer("local", true, true), joining_peer("known", false, true)],
            current.as_slice(),
            "already configured",
        ),
        (
            vec![joining_peer("local", true, true), joining_peer("new", false, true)],
            current.as_slice(),
            "missing site-known",
        ),
    ];
    for (sites, existing, expected) in cases {
        let error = system.plan_join(sites, existing).err().expect("invalid join");
        assert!(error.downcast_ref::<crate::SRError>().is_some());
        assert!(error.to_string().contains(expected), "{error}");
    }
}

#[test]
fn unlinking_selects_remote_endpoints_and_marks_removing_the_local_site_separately() {
    let system = wired_topology();
    let peers = [
        named_peer("local", "https://local.example"),
        named_peer("east", "https://east.example"),
        named_peer("west", "https://west.example"),
    ];
    let state = crate::SrState {
        peers: peers
            .iter()
            .map(|peer| (peer.deployment_id.clone(), peer.clone()))
            .collect(),
        ..Default::default()
    };
    let east = admin_types::SRRemoveReq {
        site_names: vec!["site-east".to_owned()],
        ..Default::default()
    };
    let plan = system.plan_unlink(&state, &east).unwrap();
    assert_eq!(plan.our_name, "site-local");
    assert_eq!(plan.endpoints, ["https://east.example"]);
    assert!(!plan.unlink_self);
    assert_eq!(plan.remaining_peers.len(), 2);
    assert!(plan.remaining_peers.contains_key("local") && plan.remaining_peers.contains_key("west"));

    let all = admin_types::SRRemoveReq {
        remove_all: true,
        ..Default::default()
    };
    let mut plan = system.plan_unlink(&state, &all).unwrap();
    plan.endpoints.sort();
    assert!(plan.unlink_self);
    assert_eq!(plan.endpoints, ["https://east.example", "https://west.example"]);
    assert_eq!(plan.remaining_peers.keys().collect::<Vec<_>>(), ["local"]);

    let unknown = admin_types::SRRemoveReq {
        site_names: vec!["site-unknown".to_owned()],
        ..Default::default()
    };
    assert!(matches!(
        system.plan_unlink(&state, &unknown).err().unwrap().downcast_ref(),
        Some(SrConfigError::MissingConfig)
    ));
}

#[test]
fn removal_reports_a_remote_failure_but_requires_local_targets_to_clear_for_partial_changes() {
    let system = wired_topology();
    let sites = [
        named_peer("local", "https://local.example"),
        named_peer("east", "https://east.example"),
    ];
    let partial = admin_types::SRRemoveReq {
        site_names: vec!["site-east".to_owned()],
        ..Default::default()
    };
    let plan = cors_replication::plan_removal(&sites, &partial).unwrap();
    assert_eq!(plan.endpoints, ["https://east.example"]);
    assert_eq!(plan.remaining_peers["local"], sites[0]);
    assert_eq!(system.find_failed_peer(&plan, &partial, &HashMap::new()).unwrap(), "");

    let remote_failed = HashMap::from([
        ("east".to_owned(), Err(anyhow::anyhow!("peer unavailable"))),
        ("local".to_owned(), Ok(())),
    ]);
    assert_eq!(
        system.find_failed_peer(&plan, &partial, &remote_failed).unwrap(),
        "east"
    );
    let local_failed = HashMap::from([("local".to_owned(), Err(anyhow::anyhow!("targets not cleared")))]);
    let error = system.find_failed_peer(&plan, &partial, &local_failed).unwrap_err();
    assert_eq!(
        error.downcast_ref::<crate::SRError>().unwrap().code,
        crate::ERR_SITE_REPLICATION_PEER_RESP
    );
    assert_eq!(
        error.to_string(),
        "unable to update peer site-local: targets not cleared"
    );
    let all = admin_types::SRRemoveReq {
        remove_all: true,
        ..Default::default()
    };
    assert_eq!(system.find_failed_peer(&plan, &all, &local_failed).unwrap(), "local");
}

#[tokio::test]
async fn an_edit_locates_peers_and_refuses_redundant_endpoint_or_local_sync_changes() {
    let system = wired_topology();
    let sites = [
        named_peer("local", "https://local.example"),
        named_peer("east", "https://east.example"),
    ];
    let missing = named_peer("other", "");
    assert!(!system.check_edit_target(&sites, &missing).await.unwrap());

    let sync = admin_types::PeerInfo {
        sync_state: admin_types::SYNC_ENABLED,
        ..named_peer("east", "")
    };
    assert!(system.check_edit_target(&sites, &sync).await.unwrap());
    let bandwidth = admin_types::PeerInfo {
        default_bandwidth: admin_types::BucketBandwidth {
            is_set: true,
            limit: 100,
            ..Default::default()
        },
        ..named_peer("east", "")
    };
    assert!(system.check_edit_target(&sites, &bandwidth).await.unwrap());
    let local_sync = admin_types::PeerInfo {
        sync_state: admin_types::SYNC_ENABLED,
        ..named_peer("local", "")
    };
    assert!(
        system
            .check_edit_target(&sites, &local_sync)
            .await
            .unwrap_err()
            .to_string()
            .contains("rather than the local cluster")
    );
    assert!(
        system
            .check_edit_target(&sites, &sites[1])
            .await
            .unwrap_err()
            .to_string()
            .contains("already configured")
    );
}

#[test]
fn a_peer_edit_updates_sync_and_endpoint_without_overwriting_the_other_settings() {
    let system = wired_topology();
    let previous = admin_types::PeerInfo {
        replicate_ilm_expiry: true,
        ..named_peer("east", "https://east.example")
    };
    let mut state = crate::SrState {
        peers: HashMap::from([("east".to_owned(), previous.clone())]),
        ..Default::default()
    };
    let request = admin_types::PeerInfo {
        sync_state: admin_types::SYNC_ENABLED,
        ..named_peer("east", "https://east-new.example")
    };
    let mut message = "updated".to_owned();
    let change = system.apply_peer_change(&mut state, &request, &mut message).unwrap();

    assert_eq!(change.previous, previous);
    assert_eq!(change.updated.endpoint, "https://east-new.example");
    assert_eq!(change.updated.sync_state, admin_types::SYNC_ENABLED);
    assert!(change.updated.replicate_ilm_expiry);
    assert_eq!(state.peers["east"], change.updated);
    assert_eq!(
        message,
        "updated\n- sync state enable for peer site-east\n- endpoint https://east-new.example for peer site-east"
    );

    let local_bandwidth = admin_types::PeerInfo {
        default_bandwidth: admin_types::BucketBandwidth {
            is_set: true,
            limit: 100,
            ..Default::default()
        },
        ..named_peer("local", "")
    };
    let error = system
        .apply_peer_change(&mut state, &local_bandwidth, &mut message)
        .err()
        .unwrap();
    assert!(error.to_string().contains("expecting a peer deployment-id"));
    assert!(!state.peers.contains_key("local"));
}

#[test]
fn a_peer_join_keeps_expiry_replication_enabled_for_new_sites() {
    let system = wired_topology();
    let existing = admin_types::PeerInfo {
        replicate_ilm_expiry: true,
        ..named_peer("east", "https://east.example")
    };
    system.state.write().peers.insert("east".into(), existing.clone());
    let local = joining_peer("local", true, false);
    let east = joining_peer("east", false, false);
    let mut west = joining_peer("west", false, true);
    west.peer_site.endpoint = "https://west.example".into();
    let plan = system.plan_join(vec![east, local, west], &[existing]).unwrap();
    let credentials = crate::internal::auth::Credentials {
        access_key: crate::SITE_REPLICATOR_SVC_ACC.into(),
        ..Default::default()
    };

    let request = system.build_join_request(&plan, &credentials, "unit-site-key", &admin_types::SRAddOptions::default());
    assert_eq!(request.svc_acct_access_key, crate::SITE_REPLICATOR_SVC_ACC);
    assert_eq!(request.peers.len(), 3);
    assert!(request.peers.values().all(|peer| peer.replicate_ilm_expiry));
    assert_eq!(request.peers["west"].endpoint, "https://west.example");
    assert_eq!(request.peers["west"].deployment_id, "west");
}

#[tokio::test]
async fn a_join_with_a_malformed_remote_endpoint_fails_before_changing_the_topology() {
    let system = wired_topology();
    let bad = admin_types::PeerSite { name: "west".into(), endpoint: "https://".into(), ..Default::default() };
    let error = system.add_peer_clusters(system.deps().repl, vec![bad], admin_types::SRAddOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("unable to create site client for west"));
    let (state, enabled) = system.state_snapshot();
    assert!(state.peers.is_empty());
    assert!(!enabled);
}

#[tokio::test]
async fn a_join_request_that_omits_this_site_is_rejected_before_installing_its_peers() {
    let system = wired_topology();
    let request = admin_types::SRPeerJoinReq {
        peers: HashMap::from([("east".into(), named_peer("east", "https://east.example"))]),
        ..Default::default()
    };
    let error = system.peer_join_req(system.deps().repl, request).await.unwrap_err();
    assert_eq!(error.to_string(), super::constants::ERR_SR_SELF_NOT_FOUND.to_string());
    assert!(system.clone_state().peers.is_empty());
}

#[tokio::test]
async fn a_linked_peer_is_not_marked_enabled_when_the_local_join_state_cannot_be_saved() {
    let system = wired_topology();
    let plan = system.plan_join(vec![joining_peer("local", true, true), joining_peer("east", false, true)], &[]).unwrap();
    let credentials = crate::internal::auth::Credentials::default();
    let request = system.build_join_request(&plan, &credentials, "unit-site-key", &admin_types::SRAddOptions::default());
    let status = system.save_joined_state(system.deps().repl, &plan, &request, &credentials).await.unwrap_err();
    assert_eq!(status.status, admin_types::REPLICATE_ADD_STATUS_PARTIAL);
    assert!(status.err_detail.contains("unable to save cluster-replication state on local"));
    assert!(!system.is_enabled());
    assert!(system.clone_state().peers.is_empty());
}

#[tokio::test]
async fn the_iam_heal_loop_records_a_successful_noop_while_site_replication_is_disabled() {
    use std::sync::atomic::Ordering;

    let system = wired_topology();
    assert_eq!(system.iam_revision_metrics.heal_last_success.load(Ordering::SeqCst), 0);
    system.heal_iam_deletions(&s3lite_ctx::Ctx::background()).await.unwrap();
    assert!(system.iam_revision_metrics.heal_last_success.load(Ordering::SeqCst) > 0);
    assert_eq!(system.iam_revision_metrics.heal_failures.load(Ordering::SeqCst), 0);
    assert!(system.iam_revision_progress.lock().is_empty());
}

#[test]
fn the_wrapper_of_a_replicated_item_reads_through_to_the_document_it_carries() {
    let user = SrUserInfo {
        user_info: admin_types::UserInfo { policy_name: "read-only".into(), ..Default::default() },
        deployment_id: "west".into(),
    };
    assert_eq!(user.policy_name, "read-only", "the wrapper derefs to the user document it came with");
    assert_eq!(user.deployment_id, "west", "the site the document arrived from stays on the wrapper");

    let group = SrGroupDesc {
        group_desc: admin_types::GroupDesc { name: "team".into(), ..Default::default() },
        deployment_id: "west".into(),
    };
    assert_eq!(group.name, "team", "the same holds for a group description");

    let policy = SrPolicy { sriam_policy: admin_types::SRIAMPolicy { policy: b"<Policy/>".to_vec(), updated_at: at(20) }, deployment_id: "west".into() };
    let mut stats = SrPolicyStatsSummary { policy, ..Default::default() };
    assert_eq!(stats.policy.updated_at, at(20), "the document of a summarized policy is reached through its own wrapper");
    stats.policy_mismatch = true;
    assert!(stats.sr_policy_stats_summary.policy_mismatch, "writing a summary field goes through the mutable deref to the summary itself");
}
