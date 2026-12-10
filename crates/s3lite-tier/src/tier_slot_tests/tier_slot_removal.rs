use super::*;

fn add_memory_tier(manager: &crate::TierConfigMgr) -> Arc<dyn WarmBackend> {
    let driver: Arc<dyn WarmBackend> = Arc::new(crate::WarmBackendAzure {
        tier: crate::CloudTier {
            store: Arc::new(object_store::memory::InMemory::new()),
            bucket: "cold".to_string(),
            prefix: "abc".to_string(),
            storage_class: String::new(),
        },
    });
    let tier = admin::TierConfig {
        version: admin::TIER_CONFIG_VER.to_string(),
        type_: admin::AZURE,
        name: "COLD".to_string(),
        azure: Some(admin::TierAzure { name: "COLD".to_string(), bucket: "cold".to_string(), prefix: "abc".to_string(), ..Default::default() }),
        ..Default::default()
    };
    manager.tiers.write().insert("COLD".to_string(), tier);
    manager.drivercache.write().insert("COLD".to_string(), driver.clone());
    driver
}

#[tokio::test]
async fn removing_a_tier_without_force_requires_its_backend_to_be_empty() {
    let manager = config_manager();
    let driver = add_memory_tier(&manager);
    driver.put("object", Box::new(Cursor::new(b"a")), 1).await.unwrap();

    let ctx = Ctx::background();
    let error = manager.remove_entries(&ctx, "COLD", false).await.unwrap_err();
    let error = s3lite_errkit::find::<_, s3lite_types::reloc::usage::AdminError>(&error).expect("backend holds an object");
    assert_eq!(error.code, s3lite_types::reloc::usage::ERR_TIER_BACKEND_NOT_EMPTY.code);
    assert!(manager.is_tier_valid("COLD"));
    assert!(Arc::ptr_eq(&driver, &manager.get_driver(&ctx, "COLD").await.unwrap()));

    driver.remove_entries("object", s3lite_ports::cmd::RemoteVersionID::default()).await.unwrap();
    manager.remove_entries(&ctx, "COLD", false).await.unwrap();
    assert!(!manager.is_tier_valid("COLD"));
    assert!(manager.drivercache.read().is_empty());
}

#[tokio::test]
async fn verifying_a_cached_tier_cleans_up_the_probe_and_forced_removal_preserves_data() {
    let ctx = Ctx::background();
    let manager = config_manager();
    let driver = add_memory_tier(&manager);
    assert!(!driver.in_use().await.unwrap());
    manager.verify(&ctx, "COLD").await.unwrap();
    assert!(!driver.in_use().await.unwrap(), "verification removes its own probe");
    assert!(Arc::ptr_eq(&driver, &manager.get_driver(&ctx, "COLD").await.unwrap()));

    let version = driver.put("object", Box::new(Cursor::new(b"stored")), 6).await.unwrap();
    assert!(driver.in_use().await.unwrap());
    manager.remove_entries(&ctx, "COLD", true).await.unwrap();
    assert!(!manager.is_tier_valid("COLD"));
    assert!(manager.drivercache.read().is_empty());

    let mut data = driver.get_value("object", version, Default::default()).await.unwrap();
    let mut bytes = Vec::new();
    data.read_to_end(&mut bytes).await.unwrap();
    assert_eq!(bytes, b"stored");
}

#[tokio::test]
async fn add_rejects_malformed_configs_and_backend_creation_failures_before_installing() {
    let ctx = Ctx::background();
    let manager = config_manager();
    let mut wrong_version = s3_tier("WRONG-VERSION");
    wrong_version.version = "unsupported".to_string();
    let mut missing_backend = s3_tier("MISSING-BACKEND");
    missing_backend.s3 = None;

    for (tier, expected) in [
        (wrong_version, admin::TierConfigError::InvalidConfigVersion),
        (s3_tier(""), admin::TierConfigError::NameEmpty),
        (missing_backend, admin::TierConfigError::InvalidConfig),
    ] {
        let error = manager.add_entry(&ctx, tier, false).await.unwrap_err();
        assert!(s3lite_errkit::has(&error, &expected), "{error:#}");
    }

    let mut invalid_endpoint = s3_tier("UNREACHABLE");
    invalid_endpoint.s3.as_mut().unwrap().endpoint = "not a URL".to_string();
    let error = manager.add_entry(&ctx, invalid_endpoint, false).await.unwrap_err();
    let invalid = s3lite_errkit::find::<_, s3lite_types::reloc::usage::AdminError>(&error).expect("invalid configured backend");
    assert_eq!(invalid.code, s3lite_types::reloc::usage::ERR_TIER_INVALID_CONFIG.code);
    assert!(manager.empty());
    assert!(manager.drivercache.read().is_empty());
}

#[tokio::test]
async fn edit_and_removal_preserve_the_configuration_when_the_backend_cannot_be_constructed() {
    let ctx = Ctx::background();
    let manager = config_manager();
    let driver = add_memory_tier(&manager);
    let mut broken = s3_tier("REMOTE");
    let backend = broken.s3.as_mut().unwrap();
    backend.access_key = "old-access".to_string();
    backend.secret_key = "old-secret".to_string();
    backend.endpoint = "not a URL".to_string();
    manager.tiers.write().insert("REMOTE".to_string(), broken);
    let creds = admin::TierCreds {
        access_key: "new-access".to_string(),
        secret_key: "new-secret".to_string(),
        ..Default::default()
    };
    let edited = manager.edit(&ctx, "REMOTE", creds).await.unwrap_err();
    let removed = manager.remove_entries(&ctx, "REMOTE", true).await.unwrap_err();
    for error in [edited, removed] {
        let invalid = s3lite_errkit::find::<_, s3lite_types::reloc::usage::AdminError>(&error).expect("invalid configured backend");
        assert_eq!(invalid.code, s3lite_types::reloc::usage::ERR_TIER_INVALID_CONFIG.code);
    }
    let original = manager.tiers.read()["REMOTE"].s3.clone().unwrap();
    assert_eq!(original.access_key, "old-access");
    assert_eq!(original.secret_key, "old-secret");
    assert!(!manager.drivercache.read().contains_key("REMOTE"));
    assert!(Arc::ptr_eq(&driver, &manager.get_driver(&ctx, "COLD").await.unwrap()));
}

#[tokio::test]
async fn plain_config_reader_keeps_the_encoded_size_and_requests_maximum_parity() {
    let manager = config_manager();
    manager.tiers.write().insert("COLD".to_string(), s3_tier("COLD"));
    let expected_size = manager.bytes().unwrap().len() as i64;
    let (reader, options) = manager
        .config_reader(&Ctx::background(), &s3lite_kernel::domain::kernel::sysdirs::SysDirs::standard())
        .await
        .unwrap();
    assert_eq!(reader.size(), expected_size);
    assert!(reader.reader.is_some());
    assert!(options.max_parity);
    assert!(options.user_defined.is_empty(), "unencrypted configs need no encryption metadata");
}

#[tokio::test]
async fn cached_driver_is_reused_and_forced_removal_evicts_the_driver_and_tier() {
    let manager = config_manager();
    let mut tier = s3_tier("COLD");
    let config = tier.s3.as_mut().unwrap();
    config.access_key = "access".to_string();
    config.secret_key = "secret".to_string();
    manager.tiers.write().insert("COLD".to_string(), tier);

    assert!(manager.drivercache.read().is_empty());
    let first = manager.get_driver(&Ctx::background(), "COLD").await.unwrap();
    assert!(Arc::ptr_eq(&first, &manager.drivercache.read()["COLD"]));
    let second = manager.get_driver(&Ctx::background(), "COLD").await.unwrap();
    assert!(Arc::ptr_eq(&first, &second), "cached lookups return the same backend");

    manager.remove_entries(&Ctx::background(), "COLD", true).await.unwrap();
    assert!(manager.empty());
    assert!(manager.list_tiers().is_empty());
    assert!(!manager.is_tier_valid("COLD"));
    assert!(manager.drivercache.read().is_empty(), "forced removal evicts the cached backend");
}

#[test]
fn sweep_queues_only_a_completed_unversioned_remote_copy() {
    let app: &'static s3lite_service_core::cmd::AppState = Box::leak(Box::new(s3lite_service_core::cmd::AppState::new()));
    let object_layer: Arc<dyn ObjectLayer> = Arc::new(tier_config_layer_fixture::ConfigLayer(
        TierConfigStore::read_only(SysDirs::standard(), None),
    ));
    let (sender, mut receiver) = tokio::sync::mpsc::channel(2);
    let expiry = Arc::new(ExpiryState {
        mu: parking_lot::RwLock::new(()),
        workers: parking_lot::RwLock::new(Some(Arc::new(vec![sender]))),
        ctx: Ctx::background(),
        obj_api: object_layer,
        stats: ExpiryStats::default(),
        app,
    });
    app.ilm.set_expiry_state(expiry);

    sweeper_for_test("pending").sweep(&app.ilm);
    let mut versioned = sweeper_for_test(lifecycle::TRANSITION_COMPLETE);
    versioned.with_versioning(true, false).sweep(&app.ilm);
    assert!(receiver.try_recv().is_err(), "pending transitions and versioned delete markers keep their remote copies");

    let completed = sweeper_for_test(lifecycle::TRANSITION_COMPLETE);
    completed.sweep(&app.ilm);
    let queued = receiver.try_recv().unwrap().unwrap();
    let entry = queued.as_any().downcast_ref::<s3lite_service_core::cmd::Jentry>().unwrap();
    assert_eq!(
        (entry.bucket.as_str(), entry.object.as_str(), entry.remote_object.as_str(), entry.remote_version_id.as_str(), entry.tier_name.as_str()),
        ("bucket", "object", "remote-name", "remote-version", "COLD")
    );
    assert!(receiver.try_recv().is_err());
}
