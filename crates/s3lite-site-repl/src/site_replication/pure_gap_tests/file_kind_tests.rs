use super::*;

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
