use super::*;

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
        assert_eq!(error.to_string(), super::super::ERR_SR_OBJECT_LAYER_NOT_READY.to_string(), "{step}");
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
    assert!(peer.calls().iter().all(|call| !matches!(call, super::super::world_tests::peer::Call::BucketMeta(_))));
}
