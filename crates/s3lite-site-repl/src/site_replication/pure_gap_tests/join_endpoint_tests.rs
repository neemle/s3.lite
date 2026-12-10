use super::*;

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
    assert_eq!(error.to_string(), super::super::constants::ERR_SR_SELF_NOT_FOUND.to_string());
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
