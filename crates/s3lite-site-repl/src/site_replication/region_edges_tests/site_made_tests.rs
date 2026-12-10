use super::*;

#[tokio::test]
async fn a_peer_that_cannot_be_reached_fails_what_is_made_or_healed_on_the_peers() {
    let (world, _peer) = with_bucket().await;
    let state = world.site.clone_state();
    let options = crate::MakeBucketOptions { versioning_enabled: true, created_at: at(100), ..Default::default() };
    let options_map = std::collections::HashMap::new();
    let west = url::Url::parse(&state.peers["west"].endpoint).unwrap();
    world.targets.mark_offline(&west);
    let made = world.site.make_bucket_on_peers(&state, "photos", &options, &options_map).await.unwrap_err();
    assert!(made.to_string().to_lowercase().contains("offline"), "{made}");
    let configured = world.site.configure_bucket_replication_on_peers(&state, "photos").await.unwrap_err();
    assert!(configured.to_string().to_lowercase().contains("offline"), "{configured}");
    // a user that was deleted has to be deleted on the peers too
    world.seed_iam().await;
    world.iam.delete_user(&Ctx::background(), "alice", true).await.unwrap();
    let healed = world.site.heal_iam_deletions(&Ctx::background()).await.unwrap_err();
    assert!(healed.to_string().to_lowercase().contains("offline"), "{healed}");
}

#[tokio::test]
async fn a_state_on_the_drives_that_cannot_be_read_is_refused_and_leaves_the_site_as_it_is() {
    let (world, _peer) = world_with_peer().await;
    let path = super::super::err_sr::get_sr_state_file_path();
    let store = |text: &'static str| crate::save_config(&crate::GLOBAL_CONTEXT, &world.layer, &path, text.as_bytes());
    store("not json").await.unwrap();
    assert!(world.site.load_from_disk(&world.layer).await.is_err(), "no version can be read");
    store(r#"{"version":2}"#).await.unwrap();
    let error = world.site.load_from_disk(&world.layer).await.unwrap_err();
    assert!(error.to_string().contains("Unexpected ClusterRepl state version: 2"), "{error}");
    store(r#"{"version":1,"peers":5}"#).await.unwrap();
    assert!(world.site.load_from_disk(&world.layer).await.is_err(), "the setup of the sites is no setup");
    assert!(world.site.is_enabled(), "the state the site holds is not replaced by what cannot be read");
}

#[tokio::test]
async fn a_resync_whose_state_or_buckets_cannot_be_read_is_not_started_or_cancelled() {
    let (world, _peer) = world_with_peer().await;
    world.install_resync();
    world.objects.add_bucket("photos", at(100));
    let dublin = admin_types::PeerInfo { deployment_id: "west".into(), name: "Dublin".into(), ..Default::default() };
    world.objects.fail_reads(true);
    assert!(world.site.start_resync(repl_of(&world), &world.layer, dublin.clone()).await.is_err(), "the status of the last resync cannot be read");
    assert!(world.site.cancel_resync(repl_of(&world), &world.layer, dublin.clone()).await.is_err());
    world.objects.fail_reads(false);

    world.objects.fail("list_buckets");
    assert!(world.site.start_resync(repl_of(&world), &world.layer, dublin).await.is_err(), "the buckets to resync cannot be listed");
}

#[tokio::test]
async fn the_status_of_a_site_whose_own_report_cannot_be_made_is_an_error() {
    let (world, _peer) = world_with_peer().await;
    world.objects.add_bucket("photos", at(100));
    world.objects.fail("get_bucket_info");
    let options = admin_types::SRStatusOptions { entity: admin_types::SR_BUCKET_ENTITY, entity_value: "photos".into(), ..Default::default() };
    assert!(world.site.compute_site_replication_status(repl_of(&world), &world.layer, options.clone()).await.is_err());
    assert!(world.site.site_replication_status(repl_of(&world), &world.layer, options).await.is_err());
    assert!(world.site.heal_buckets(&world.layer).await.is_err(), "a bucket whose status cannot be made stops the heal");
}

#[tokio::test]
async fn a_peer_the_site_has_no_credentials_for_cannot_be_asked_for_its_report() {
    let (world, _peer) = world_with_peer().await;
    let mut state = world.site.clone_state();
    state.service_account_access_key = "an-account-that-was-never-made".into();
    let peer = state.peers["west"].clone();
    assert!(world.site.fetch_peer_report(&state, &peer, &admin_types::SRStatusOptions::default()).await.is_err());
    // the sessions a peer sends cannot be verified without the signing key of the group either
    let session = admin_types::SRSTSCredential::default();
    let error = world.site.verified_sts_credentials(&session).unwrap_err();
    assert!(error.to_string().contains("STS credential could not be verified"), "the key is there, the token is none: {error}");
    world.app.repl.site_replicator_cred.set("");
    world.iam.delete_service_account(&Ctx::background(), crate::SITE_REPLICATOR_SVC_ACC, false).await.unwrap();
    let error = world.site.verified_sts_credentials(&session).unwrap_err();
    assert!(!error.to_string().contains("STS credential could not be verified"), "no account, no signing key: {error}");
}

#[tokio::test]
async fn a_site_that_leaves_the_group_while_the_status_is_made_has_no_metrics_to_give() {
    let (world, peer) = world_with_peer().await;
    let site = world.site.clone();
    peer.on_meta_info(move || {
        let site = site.clone();
        Box::pin(async move {
            site.save_to_disk(crate::SrState::default()).await.unwrap();
        })
    });
    let options = admin_types::SRStatusOptions { metrics: true, ..Default::default() };
    let error = world.site.compute_site_replication_status(repl_of(&world), &world.layer, options).await.unwrap_err();
    assert_eq!(error.to_string(), crate::ERR_SR_NOT_ENABLED.to_string());
}

#[tokio::test]
async fn the_rules_towards_a_removed_site_stay_where_the_metadata_system_cannot_change_them() {
    use super::super::world_tests::ReplicationAnswer;
    let towards = "arn:s3lite:replication::west:photos";
    let config = |rules| Some(ReplicationAnswer::Config(crate::internal::bucket::replication::Config { rules, ..Default::default() }));

    // the buckets cannot be listed
    let (world, _peer) = world_with_peer().await;
    world.objects.fail("list_buckets");
    assert!(world.site.remove_remote_targets_for_endpoint(repl_of(&world), &world.layer, &[], false).await.is_err());
    world.objects.heal("list_buckets");

    // the configuration of a bucket cannot be read
    world.objects.add_bucket("photos", at(100));
    *world.meta.replication.lock().unwrap() = Some(ReplicationAnswer::Failing);
    let error = world.site.remove_remote_targets_for_endpoint(repl_of(&world), &world.layer, &[], false).await.unwrap_err();
    assert!(error.to_string().contains("unreadable"), "{error}");

    // the only rule leads to the removed site and the configuration cannot be deleted
    *world.meta.replication.lock().unwrap() = config(vec![rule_to(towards, "to-west")]);
    world.meta.refuse("delete");
    let error = world.site.remove_replication_rules_to("photos", &doomed(towards)).await.unwrap_err();
    assert!(error.to_string().contains("delete refused"), "{error}");

    // another rule is kept and the configuration cannot be stored without the rule that goes
    *world.meta.replication.lock().unwrap() = config(vec![rule_to(towards, "to-west"), rule_to("arn:aws:s3:::elsewhere", "to-elsewhere")]);
    world.meta.refuse("update");
    let error = world.site.remove_replication_rules_to("photos", &doomed(towards)).await.unwrap_err();
    assert!(error.to_string().contains("update refused"), "{error}");
    assert!(world.meta.writes().is_empty());
}

#[tokio::test]
async fn a_target_that_cannot_be_stored_after_it_was_made_fails_the_setup_of_replication() {
    let (world, _peer) = world_with_peer().await;
    world.objects.add_bucket("photos", at(100));
    world.meta.refuse("update");
    let error = world.site.peer_bucket_configure_repl_handler(repl_of(&world), "photos").await.unwrap_err();
    assert!(error.to_string().contains("update refused"), "{error}");
    assert_eq!(world.targets.set_calls().len(), 1, "the target was made before it could not be stored");
}

#[tokio::test]
async fn a_rule_of_the_bucket_that_is_no_valid_rule_fails_the_setup_of_replication() {
    use super::super::world_tests::ReplicationAnswer;
    let (world, _peer) = world_with_peer().await;
    world.objects.add_bucket("photos", at(100));
    let arn = "arn:s3lite:replication::west:photos";
    let host = world.site.cluster_info().sites.into_iter().find(|site| site.deployment_id == "west").unwrap().endpoint.trim_start_matches("http://").to_string();
    world.targets.hold("photos", admin_types::BucketTarget { source_bucket: "photos".into(), target_bucket: "photos".into(), endpoint: host, type_: admin_types::REPLICATION_SERVICE, arn: arn.into(), deployment_id: "west".into(), ..Default::default() });
    // a rule that was stored without a status
    *world.meta.replication.lock().unwrap() = Some(ReplicationAnswer::Config(crate::internal::bucket::replication::Config { rules: vec![rule_to(arn, "site-repl-west"), rule_to(arn, "legacy")], ..Default::default() }));
    let error = world.site.peer_bucket_configure_repl_handler(repl_of(&world), "photos").await.unwrap_err();
    assert!(!error.to_string().is_empty());
    assert!(world.meta.writes().is_empty(), "an invalid configuration is not stored");
}
