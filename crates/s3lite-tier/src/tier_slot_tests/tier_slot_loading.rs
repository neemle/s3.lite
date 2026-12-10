use super::*;

pub(super) struct TierConfigStore {
    pub(super) dirs: SysDirs,
    pub(super) body: Mutex<Option<Vec<u8>>>,
    pub(super) refuse_next_write: Option<AtomicBool>,
}

impl TierConfigStore {
    pub(super) fn read_only(dirs: SysDirs, body: Option<Vec<u8>>) -> Self {
        Self { dirs, body: Mutex::new(body), refuse_next_write: None }
    }

    fn refuse_first_write(dirs: SysDirs, body: Vec<u8>) -> Self {
        Self {
            refuse_next_write: Some(AtomicBool::new(true)),
            ..Self::read_only(dirs, Some(body))
        }
    }
}

#[tokio::test]
async fn public_loader_reads_the_config_from_the_object_layer_namespace() {
    let original = config_manager();
    original.tiers.write().insert("COLD".to_owned(), s3_tier("COLD"));
    let layer = tier_config_layer_fixture::ConfigLayer(TierConfigStore::read_only(
        SysDirs::new(".tier-test.sys").unwrap(),
        Some(original.bytes().unwrap()),
    ));

    let restored = crate::lowered::load_tier_config(original.repl, original.host, &Ctx::background(), &layer).await.unwrap();

    let tiers = restored.list_tiers();
    assert_eq!(tiers.len(), 1);
    assert_eq!(tiers[0].name, "COLD");
    assert_eq!(tiers[0].s3.as_ref().unwrap().bucket, "cold");
}

#[tokio::test]
async fn failed_save_keeps_the_stored_config_and_retry_replaces_it() {
    use tier_config_layer_fixture::ConfigLayer;

    let ctx = Ctx::background();
    let manager = config_manager();
    manager.tiers.write().insert("PREVIOUS".to_string(), s3_tier("PREVIOUS"));
    let previous = manager.bytes().unwrap();
    let layer = ConfigLayer(TierConfigStore::refuse_first_write(SysDirs::new(".tier-test.sys").unwrap(), previous.clone()));
    manager.tiers.write().clear();
    manager.tiers.write().insert("COLD".to_string(), s3_tier("COLD"));

    let error = manager.save(&ctx, &layer).await.unwrap_err();
    let denied = error.downcast_ref::<std::io::Error>().expect("object layer write refusal");
    assert_eq!(denied.kind(), std::io::ErrorKind::PermissionDenied);
    assert_eq!(denied.to_string(), "config write refused");
    assert_eq!(layer.0.body.lock().unwrap().as_deref(), Some(previous.as_slice()));
    assert!(manager.is_tier_valid("COLD"));

    manager.save(&ctx, &layer).await.unwrap();
    let saved = layer.0.body.lock().unwrap().clone().unwrap();
    assert_eq!(saved, manager.bytes().unwrap());
    assert_eq!(&saved[..2], &crate::TIER_CONFIG_FORMAT.to_le_bytes());
    assert_eq!(&saved[2..4], &crate::TIER_CONFIG_VERSION.to_le_bytes());

    let loaded = crate::lowered::load_tier_config(manager.repl, manager.host, &ctx, &layer).await.unwrap();
    assert!(loaded.is_tier_valid("COLD"));
    assert!(!loaded.is_tier_valid("PREVIOUS"));
    assert_eq!(loaded.list_tiers()[0].bucket(), "cold");
}

#[tokio::test]
async fn reloading_replaces_the_tiers_after_a_valid_configuration() {
    use tier_config_layer_fixture::ConfigLayer;
    let ctx = Ctx::background();
    let source = config_manager();
    source.tiers.write().insert("NEW".to_owned(), s3_tier("NEW"));
    let stored = ConfigLayer(TierConfigStore::read_only(SysDirs::standard(), Some(source.bytes().unwrap())));

    let manager = Arc::new(config_manager());
    manager.tiers.write().insert("OLD".to_owned(), s3_tier("OLD"));
    let driver: Arc<dyn WarmBackend> = Arc::new(crate::WarmBackendAzure {
        tier: crate::CloudTier {
            store: Arc::new(object_store::memory::InMemory::new()),
            bucket: "cold".to_owned(),
            prefix: "backup".to_owned(),
            storage_class: String::new(),
        },
    });
    manager.drivercache.write().insert("OLD".to_owned(), driver);
    let initial = manager.refreshed_at();

    let invalid = ConfigLayer(TierConfigStore::read_only(SysDirs::standard(), Some(vec![1, 0, 2, 0])));
    let error = manager.reload(&ctx, &invalid).await.unwrap_err();
    assert_eq!(error.to_string(), "tierConfigInit: no data");
    assert_eq!(manager.refreshed_at(), initial);
    assert!(manager.is_tier_valid("OLD"));

    let missing = ConfigLayer(TierConfigStore::read_only(SysDirs::standard(), None));
    manager.reload(&ctx, &missing).await.unwrap();
    assert_ne!(manager.refreshed_at(), initial);
    assert!(manager.drivercache.read().contains_key("OLD"));

    manager.clone().initialize(&ctx, Arc::new(stored)).await.unwrap();
    assert!(!manager.is_tier_valid("OLD"));
    assert!(manager.is_tier_valid("NEW"));
    assert!(manager.drivercache.read().is_empty());
}

#[tokio::test]
async fn incomplete_server_credentials_leave_the_configured_tier_unchanged() {
    let manager = config_manager();
    let tier = admin::TierConfig {
        version: admin::TIER_CONFIG_VER.to_owned(),
        type_: admin::SRV,
        name: "COLD".to_owned(),
        srv: Some(admin::TierSrv {
            name: "COLD".to_owned(),
            access_key: "existing-access".to_owned(),
            secret_key: "existing-secret".to_owned(),
            ..Default::default()
        }),
        ..Default::default()
    };
    manager.tiers.write().insert("COLD".to_owned(), tier);
    let creds = admin::TierCreds { access_key: "replacement".to_owned(), ..Default::default() };
    let error = manager.edit(&Ctx::background(), "COLD", creds).await.unwrap_err();
    let error = s3lite_errkit::find::<_, s3lite_types::reloc::usage::AdminError>(&error).unwrap();
    assert_eq!(error.code, "XS3liteAdminTierMissingCredentials");
    assert_eq!(error.status_code, 403);
    assert_eq!(error.message, "Specified remote credentials are empty");
    let tiers = manager.tiers.read();
    let server = tiers["COLD"].srv.as_ref().unwrap();
    assert_eq!(server.access_key, "existing-access");
    assert_eq!(server.secret_key, "existing-secret");
    assert!(manager.drivercache.read().is_empty());
}
