//! The failures that are left to name: a site whose object layer is gone, payloads of peers that cannot be read, writes the
//! drives refuse, a sync that a peer stops half way, and the sites that cannot be reached while the group heals.
use super::world_tests::peer::PeerState;
use super::world_tests::*;
use crate::{RemoteTargetHealth as _, REG_USER, STS_USER, UNKNOWN_IAM_USER_TYPE, admin_types};
use base64::Engine as _;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::Arc;

fn at(secs: i64) -> Timestamp {
    Timestamp::from_secs_nanos(1_700_000_000 + secs, 0)
}

fn encoded(text: &str) -> Option<String> {
    Some(base64::engine::general_purpose::STANDARD.encode(text))
}

fn repl_of(world: &World) -> &'static crate::ReplState {
    world.site.deps().repl
}

/// A site grouped with a peer, holding the bucket `photos` made at 100 with its metadata stored.
async fn with_bucket() -> (World, Arc<PeerState>) {
    let (world, peer) = world_with_peer().await;
    world.objects.add_bucket("photos", at(100));
    let mut metadata = crate::new_bucket_metadata("photos");
    metadata.created = at(100);
    world.store_bucket_file(&metadata);
    world.meta.store(metadata);
    (world, peer)
}

fn tagging(key: &str) -> String {
    format!("<Tagging><TagSet><Tag><Key>{key}</Key><Value>blue</Value></Tag></TagSet></Tagging>")
}

#[tokio::test]
async fn a_site_without_an_object_layer_refuses_everything_that_needs_the_drives() {
    let (world, _peer) = world_with_peer().await;
    world.app.infra.objects.svc_set(None);
    let site = &world.site;
    let repl = repl_of(&world);
    let item = admin_types::SRBucketMeta { type_: "bucket-metadata".into(), bucket: "photos".into(), tags: encoded(&tagging("team")), updated_at: at(500), ..Default::default() };
    let errors = [
        ("metadata", site.peer_bucket_metadata_update_handler(item).await.unwrap_err()),
        ("cors", site.peer_bucket_cors_config_handler("photos", None, at(500)).await.unwrap_err()),
        ("make", site.peer_bucket_make_with_versioning_handler("photos", Default::default()).await.unwrap_err()),
        ("delete", site.peer_bucket_delete_handler("photos", Default::default()).await.unwrap_err()),
        ("list", site.list_buckets().await.unwrap_err()),
        ("sync", site.sync_to_all_peers(repl, Default::default()).await.unwrap_err()),
        ("endpoints", site.update_target_endpoints(repl, &Default::default(), &Default::default()).await.unwrap_err()),
        ("remove", site.remove_from_disk().await.unwrap_err()),
    ];
    for (step, error) in errors {
        assert_eq!(error.to_string(), super::ERR_SR_OBJECT_LAYER_NOT_READY.to_string(), "{step}");
    }
}

#[tokio::test]
async fn a_payload_that_is_no_base64_is_refused_and_nothing_is_stored() {
    let (world, _peer) = with_bucket().await;
    let site = &world.site;
    for (step, error) in [
        ("versioning", site.peer_bucket_versioning_handler("photos", Some("%%%".into()), at(500)).await.unwrap_err()),
        ("object lock", site.peer_bucket_object_lock_config_handler("photos", Some("%%%".into()), at(500)).await.unwrap_err()),
        ("encryption", site.peer_bucket_sse_config_handler("photos", Some("%%%".into()), at(500)).await.unwrap_err()),
    ] {
        assert!(error.to_string().to_lowercase().contains("base64") || error.to_string().to_lowercase().contains("invalid"), "{step}: {error}");
    }
    let item = admin_types::SRBucketMeta { type_: "bucket-metadata".into(), bucket: "photos".into(), tags: Some("%%%".into()), updated_at: at(500), ..Default::default() };
    assert!(site.peer_bucket_metadata_update_handler(item).await.is_err());
    assert!(world.meta.writes().is_empty(), "{:?}", world.meta.writes());
}

#[tokio::test]
async fn a_change_the_metadata_system_refuses_to_save_is_an_error() {
    let (world, _peer) = with_bucket().await;
    world.meta.refuse("save");
    let site = &world.site;
    let tags = admin_types::SRBucketMeta { type_: "bucket-metadata".into(), bucket: "photos".into(), tags: encoded(&tagging("team")), updated_at: at(500), ..Default::default() };
    let error = site.peer_bucket_metadata_update_handler(tags).await.unwrap_err();
    assert!(error.to_string().contains("save refused"), "{error}");
    let cors = "<CORSConfiguration><CORSRule><AllowedOrigin>https://example.com</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>";
    let error = site.peer_bucket_cors_config_handler("photos", encoded(cors), at(500)).await.unwrap_err();
    assert!(error.to_string().contains("save refused"), "{error}");
}

#[tokio::test]
async fn the_revision_of_a_deleted_identity_that_cannot_be_read_is_an_error() {
    let (world, peer) = world_with_peer().await;
    world.seed_iam().await;
    let deletion = admin_types::SRIAMItem {
        type_: admin_types::SRIAM_ITEM_IAM_USER.to_string(),
        iam_user: Some(admin_types::SRIAMUser { access_key: "alice".into(), is_delete_req: true, user_req: None }),
        updated_at: at(500),
        ..Default::default()
    };
    world.objects.fail_reads(true);
    assert!(world.site.iam_change_hook(deletion).await.is_err(), "the time of the deletion cannot be established");
    world.objects.fail_reads(false);
    assert!(peer.iam_items().is_empty(), "nothing is sent");

    // the stored metadata of a bucket that is being made cannot be read either
    let options = crate::MakeBucketOptions { versioning_enabled: true, created_at: at(10), ..Default::default() };
    world.objects.fail_reads(true);
    assert!(world.site.enable_bucket_versioning_metadata(&world.layer, "photos", &options).await.is_err());
}

#[tokio::test]
async fn the_sync_of_the_iam_data_stops_at_the_step_the_peer_stops_answering_in() {
    // the number of calls each step makes: the steps are told apart by what the peer was sent
    let (world, peer) = world_with_peer().await;
    world.seed_iam().await;
    let mut counts = Vec::new();
    let mut before = 0;
    for step in 0..6 {
        match step {
            0 => world.site.sync_policies().await.unwrap(),
            1 => world.site.sync_user_accounts().await.unwrap(),
            2 => world.site.sync_groups().await.unwrap(),
            3 => world.site.sync_policy_mappings(UNKNOWN_IAM_USER_TYPE, true).await.unwrap(),
            4 => world.site.sync_service_accounts().await.unwrap(),
            _ => world.site.sync_policy_mappings(REG_USER, false).await.unwrap(),
        }
        counts.push(peer.iam_items().len() - before);
        before = peer.iam_items().len();
    }
    assert!(counts.iter().all(|count| *count > 0), "every step has something to send: {counts:?}");
    world.site.sync_policy_mappings(STS_USER, false).await.unwrap();
    assert_eq!(peer.iam_items().len(), before, "there is no temporary account to send");

    for step in 0..6 {
        let (world, peer) = world_with_peer().await;
        world.seed_iam().await;
        peer.allow_item_calls(counts[..step].iter().sum());
        let error = world.site.sync_iam_to_all_peers().await.unwrap_err();
        assert!(!error.to_string().is_empty(), "step {step}");
        assert_eq!(peer.iam_items().len(), counts[..=step].iter().sum::<usize>() - (counts[step] - 1), "step {step} was sent up to its first item");
    }
}

#[tokio::test]
async fn the_policies_of_a_site_whose_iam_is_not_ready_cannot_be_synced() {
    let (world, peer) = world_with_peer().await;
    *world.app.iam.iam_sys.write() = Some(Arc::new(crate::new_iam_sys_with(crate::AuthCtx::of(world.app))));
    assert!(world.site.sync_policies().await.is_err());
    assert!(peer.iam_items().is_empty());
}

#[tokio::test]
async fn the_description_of_a_group_the_drives_cannot_give_fails_the_status() {
    let (world, _peer) = world_with_peer().await;
    let ctx = Ctx::background();
    let alice = admin_types::AddOrUpdateUserReq { secret_key: "alice-secret-key".into(), status: "enabled".to_string().into(), ..Default::default() };
    world.iam.create_user(&ctx, "alice", alice).await.unwrap();
    world.iam.add_users_to_group(&ctx, "ops", vec!["alice".into()]).await.unwrap();
    world.objects.fail_reads(true);
    let options = admin_types::SRStatusOptions { groups: true, ..Default::default() };
    let error = world.site.compute_site_replication_status(repl_of(&world), &world.layer, options).await.unwrap_err();
    assert!(!error.to_string().is_empty());
}

#[tokio::test]
async fn a_peer_that_refuses_the_configurations_of_a_bucket_stops_its_sync_where_it_is() {
    let options = admin_types::SRAddOptions { replicate_ilm_expiry: true, ..Default::default() };
    let expiry = b"<LifecycleConfiguration><Rule><ID>expire-old</ID><Status>Enabled</Status><Filter><Prefix>logs/</Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>";
    let cors = "<CORSConfiguration><CORSRule><AllowedOrigin>https://example.com</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>";

    // the tags of the bucket are sent, and the peer refuses them
    let (world, peer) = with_bucket().await;
    let mut metadata = crate::new_bucket_metadata("photos");
    metadata.created = at(100);
    metadata.tagging_config_xml = tagging("team").into_bytes();
    metadata.tagging_config_updated_at = at(200);
    world.meta.store(metadata);
    peer.refuse("bucket_meta");
    let error = world.site.sync_bucket(repl_of(&world), &world.layer, "photos", &options).await.unwrap_err();
    assert!(error.to_string().contains("bucket_meta refused by the peer"), "{error}");

    // the CORS configuration is the only one, and the peer refuses it
    let (world, peer) = with_bucket().await;
    let mut metadata = crate::new_bucket_metadata("photos");
    metadata.created = at(100);
    metadata.cors_config_xml = cors.as_bytes().to_vec();
    metadata.cors_config_updated_at = at(200);
    world.meta.store(metadata);
    peer.refuse("bucket_meta");
    let error = world.site.sync_bucket(repl_of(&world), &world.layer, "photos", &options).await.unwrap_err();
    assert!(error.to_string().contains("bucket_meta refused by the peer"), "{error}");

    // the expiry rules are the only thing to send, and the peer refuses them
    let (world, peer) = with_bucket().await;
    let mut metadata = crate::new_bucket_metadata("photos");
    metadata.created = at(100);
    metadata.lifecycle_config = Some(Arc::new(crate::internal::bucket::lifecycle::Lifecycle::unmarshal_xml_bytes(expiry).unwrap()));
    world.meta.store(metadata);
    peer.refuse("bucket_meta");
    let error = world.site.sync_bucket(repl_of(&world), &world.layer, "photos", &options).await.unwrap_err();
    assert!(error.to_string().contains("bucket_meta refused by the peer"), "{error}");

    // a stored policy that is no policy cannot be sent at all
    let (world, peer) = with_bucket().await;
    let mut metadata = crate::new_bucket_metadata("photos");
    metadata.created = at(100);
    metadata.policy_config_json = b"{not json".to_vec();
    metadata.policy_config_updated_at = at(200);
    world.meta.store(metadata);
    assert!(world.site.sync_bucket(repl_of(&world), &world.layer, "photos", &options).await.is_err());
    assert!(peer.calls().iter().all(|call| !matches!(call, super::world_tests::peer::Call::BucketMeta(_))));
}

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
    let path = super::err_sr::get_sr_state_file_path();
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

fn doomed(arn: &str) -> std::collections::HashMap<String, admin_types::BucketTarget> {
    [(arn.to_string(), admin_types::BucketTarget { source_bucket: "photos".into(), target_bucket: "photos".into(), arn: arn.into(), ..Default::default() })].into_iter().collect()
}

fn rule_to(arn: &str, id: &str) -> crate::internal::bucket::replication::Rule {
    crate::internal::bucket::replication::Rule { id: id.into(), destination: crate::internal::bucket::replication::Destination { bucket: arn.into(), arn: arn.into(), ..Default::default() }, ..Default::default() }
}

#[tokio::test]
async fn the_rules_towards_a_removed_site_stay_where_the_metadata_system_cannot_change_them() {
    use super::world_tests::ReplicationAnswer;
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
    use super::world_tests::ReplicationAnswer;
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
