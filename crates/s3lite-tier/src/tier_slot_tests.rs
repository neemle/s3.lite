//! The slot of the tier manager: the concrete manager is read back through it, and a slot that is empty or holds another type panics.
use async_trait::async_trait;
use s3lite_admin_types as admin;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef, ReadRequest};
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_state::Svc;
use crate::{TierConfigEditing, TierConfigReloading, TierLookup, TierManagerHandle, TierSlot};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{ObjectInfo, ObjectNotFound};
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use s3lite_ilm::{ExpiryState, ExpiryStats, IlmSlots};
use s3lite_bucket_rules::internal::bucket::lifecycle;
use std::io::Cursor;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

#[path = "tier_config_layer_tests.rs"]
mod tier_config_layer_fixture;

#[path = "tier_refresh_and_encryption_tests.rs"]
mod tier_refresh_and_encryption_tests;

/// A tier manager that is not the one of the tier crate: it holds nothing and answers nothing.
struct Foreign;

s3lite_service_core::impl_hub_any!(Foreign);

#[async_trait]
impl TierLookup for Foreign {
    fn empty(&self) -> bool {
        true
    }
    fn tier_type(&self, _name: &str) -> String {
        String::new()
    }
    fn list_tiers(&self) -> Vec<admin::TierConfig> {
        Vec::new()
    }
    fn is_tier_valid(&self, _tier_name: &str) -> bool {
        false
    }
    async fn get_driver(&self, _ctx: &Ctx, _tier_name: &str) -> anyhow::Result<Arc<dyn WarmBackend>> {
        Err(anyhow::anyhow!("no driver"))
    }
}

#[async_trait]
impl TierConfigEditing for Foreign {
    async fn add_entry(&self, _ctx: &Ctx, _tier: admin::TierConfig, _ignore_in_use: bool) -> anyhow::Result<()> {
        Ok(())
    }
    async fn edit(&self, _ctx: &Ctx, _tier_name: &str, _creds: admin::TierCreds) -> anyhow::Result<()> {
        Ok(())
    }
    async fn remove_entries(&self, _ctx: &Ctx, _tier: &str, _force: bool) -> anyhow::Result<()> {
        Ok(())
    }
    async fn verify(&self, _ctx: &Ctx, _tier: &str) -> anyhow::Result<()> {
        Ok(())
    }
    async fn save(&self, _ctx: &Ctx, _obj_api: &dyn ObjectLayer) -> anyhow::Result<()> {
        Ok(())
    }
}

#[async_trait]
impl TierConfigReloading for Foreign {
    async fn reload(&self, _ctx: &Ctx, _obj_api: &dyn ObjectLayer) -> anyhow::Result<()> {
        Ok(())
    }
    fn refreshed_at(&self) -> Timestamp {
        Timestamp::default()
    }
    async fn initialize(self: Arc<Self>, _ctx: &Ctx, _obj_api: Arc<dyn ObjectLayer>) -> anyhow::Result<()> {
        Ok(())
    }
}

#[test]
fn a_slot_that_is_empty_or_holds_another_manager_panics_when_the_concrete_manager_is_read() {
    let empty: Svc<dyn TierManagerHandle> = Svc::new();
    assert!(catch_unwind(AssertUnwindSafe(|| empty.concrete_manager())).is_err(), "an empty slot");
    let foreign: Svc<dyn TierManagerHandle> = Svc::with(Arc::new(Foreign));
    let payload = catch_unwind(AssertUnwindSafe(|| foreign.concrete_manager())).err().expect("another manager");
    let text = payload.downcast_ref::<&str>().map(|text| text.to_string()).or_else(|| payload.downcast_ref::<String>().cloned()).unwrap_or_default();
    assert!(text.contains("another type than TierConfigMgr"), "{text}");
}

fn config_manager() -> crate::TierConfigMgr {
    let app: &'static s3lite_service_core::cmd::AppState = Box::leak(Box::new(s3lite_service_core::cmd::AppState::new()));
    crate::new_tier_config_mgr(&app.repl, app.host_ports())
}

fn s3_tier(name: &str) -> admin::TierConfig {
    admin::TierConfig {
        version: admin::TIER_CONFIG_VER.to_string(),
        type_: admin::S3,
        name: name.to_string(),
        s3: Some(admin::TierS3 {
            name: name.to_string(),
            endpoint: "http://127.0.0.1:9000".to_string(),
            bucket: "cold".to_string(),
            ..Default::default()
        }),
        ..Default::default()
    }
}

#[tokio::test]
async fn the_concrete_config_manager_lists_and_resolves_configured_tiers() {
    let manager = config_manager();
    assert!(manager.empty());
    assert!(manager.list_tiers().is_empty());
    assert_eq!(manager.tier_type("MISSING"), "internal");
    assert!(!manager.is_tier_valid("MISSING"));

    manager.tiers.write().insert("COLD".to_string(), s3_tier("COLD"));
    assert!(!manager.empty());
    assert!(manager.is_tier_valid("COLD"));
    assert_eq!(manager.tier_type("COLD"), admin::S3.string());
    let listed = manager.list_tiers();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, "COLD");
    assert_eq!(manager.is_tier_name_in_use("COLD"), (admin::S3, true));
    assert_eq!(manager.is_tier_name_in_use("MISSING"), (admin::UNSUPPORTED, false));
}

#[tokio::test]
async fn missing_driver_and_lowercase_tier_name_are_rejected_before_backend_creation() {
    let manager = config_manager();
    let error = manager.get_driver(&Ctx::background(), "MISSING").await.err().expect("missing tier has no driver");
    assert!(error.to_string().to_lowercase().contains("not found"), "{error:#}");

    let error = manager.add_entry(&Ctx::background(), s3_tier("cold"), true).await.unwrap_err();
    assert!(error.to_string().to_lowercase().contains("upper"), "{error:#}");
    assert!(manager.empty(), "the rejected tier is not stored");
}

#[test]
fn serialized_configuration_has_versioned_header_and_round_trips_tiers() {
    let manager = config_manager();
    manager.tiers.write().insert("COLD".to_string(), s3_tier("COLD"));
    let bytes = manager.bytes().unwrap();
    assert_eq!(&bytes[..2], &crate::TIER_CONFIG_FORMAT.to_le_bytes());
    assert_eq!(&bytes[2..4], &crate::TIER_CONFIG_VERSION.to_le_bytes());

    let restored = config_manager();
    assert!(restored.unmarshal_msg(&bytes[4..]).unwrap().is_empty());
    assert_eq!(restored.list_tiers().iter().map(|tier| tier.name.as_str()).collect::<Vec<_>>(), ["COLD"]);
}

struct TierConfigStore {
    dirs: SysDirs,
    body: Mutex<Option<Vec<u8>>>,
    refuse_next_write: Option<AtomicBool>,
}

impl TierConfigStore {
    fn read_only(dirs: SysDirs, body: Option<Vec<u8>>) -> Self {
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

#[async_trait]
impl crate::cmd::ObjectIO for TierConfigStore {
    fn store_sys_dirs(&self) -> &SysDirs {
        &self.dirs
    }

    async fn get_object_n_info(&self, _: &CancellationToken, object: ObjectRef<'_>, request: ReadRequest, _: ObjectOptions) -> anyhow::Result<GetObjectReader> {
        assert_eq!(object.bucket, self.dirs.meta());
        assert_eq!(object.object, "config/tier-config.bin");
        assert!(request.rs.is_none() && request.headers.is_empty());
        let Some(body) = self.body.lock().unwrap().clone() else {
            return Err(ObjectNotFound { bucket: object.bucket.to_string(), object: object.object.to_string(), ..Default::default() }.into());
        };
        Ok(GetObjectReader {
            reader: Box::new(Cursor::new(body)),
            obj_info: ObjectInfo::default(),
            clean_up_fns: Vec::new(),
            once: std::sync::Once::new(),
        })
    }

    async fn put_object(
        &self, _: &CancellationToken, object: ObjectRef<'_>, data: &mut PutObjReader, options: ObjectOptions,
    ) -> anyhow::Result<ObjectInfo> {
        let refuse_next = self.refuse_next_write.as_ref().expect("a read-only fixture must not write the config");
        assert_eq!(object.bucket, self.dirs.meta());
        assert_eq!(object.object, "config/tier-config.bin");
        assert!(options.max_parity);
        assert!(options.user_defined.is_empty());
        if refuse_next.swap(false, Ordering::SeqCst) {
            return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "config write refused").into());
        }

        let size = data.size();
        let mut reader = s3lite_hash::internal::hash::ArcReaderIo(data.reader.as_ref().unwrap().clone());
        let mut body = Vec::new();
        reader.read_to_end(&mut body).await?;
        assert_eq!(body.len() as i64, size);
        *self.body.lock().unwrap() = Some(body);
        Ok(ObjectInfo { size, ..Default::default() })
    }
}

#[tokio::test]
async fn loading_current_and_legacy_tier_configurations_restores_the_tier_and_its_backend() {
    let original = config_manager();
    original.tiers.write().insert("COLD".to_string(), s3_tier("COLD"));
    let current = original.bytes().unwrap();
    let mut legacy = current.clone();
    legacy[2..4].copy_from_slice(&1u16.to_le_bytes());
    let dirs = SysDirs::new(".tier-test.sys").unwrap();

    for body in [current, legacy] {
        let store = TierConfigStore::read_only(dirs.clone(), Some(body));
        let restored = crate::lowered::load_tier_config_from(original.repl, original.host, &Ctx::background(), &store).await.unwrap();
        let tiers = restored.tiers.read();
        assert_eq!(tiers.len(), 1);
        let tier = &tiers["COLD"];
        assert_eq!(tier.name, "COLD");
        assert_eq!(tier.type_, admin::S3);
        let backend = tier.s3.as_ref().unwrap();
        assert_eq!(backend.bucket, "cold");
        assert_eq!(backend.endpoint, "http://127.0.0.1:9000");
    }
}

#[tokio::test]
async fn loading_a_missing_or_invalid_tier_configuration_preserves_its_error() {
    let manager = config_manager();
    let ctx = Ctx::background();
    for body in [None, Some(Vec::new())] {
        let store = TierConfigStore::read_only(SysDirs::standard(), body);
        let error = crate::lowered::load_tier_config_from(manager.repl, manager.host, &ctx, &store).await.err().expect("missing configuration");
        assert!(s3lite_errkit::has(&error, &s3lite_etcd::cmd::ConfigError::NotFound), "{error:#}");
    }

    for (body, expected) in [
        (vec![1, 0, 2, 0], "tierConfigInit: no data"),
        (vec![0, 1, 2, 0, 0x80], "tierConfigInit: unknown format: 256"),
        (vec![1, 0, 0, 1, 0x80], "tierConfigInit: unknown version: 256"),
    ] {
        let store = TierConfigStore::read_only(SysDirs::standard(), Some(body));
        let error = crate::lowered::load_tier_config_from(manager.repl, manager.host, &ctx, &store).await.err().expect("invalid header");
        assert_eq!(error.to_string(), expected);
    }

    let store = TierConfigStore::read_only(SysDirs::standard(), Some(vec![1, 0, 2, 0, 0xc1]));
    let decode_error = manager.unmarshal_msg(&[0xc1]).unwrap_err();
    let error = crate::lowered::load_tier_config_from(manager.repl, manager.host, &ctx, &store).await.err().expect("malformed payload");
    assert_eq!(error.to_string(), decode_error.to_string());
}

#[tokio::test]
async fn editing_and_verifying_a_missing_tier_fail_but_removing_it_is_idempotent() {
    let manager = config_manager();
    let error = manager.edit(&Ctx::background(), "MISSING", admin::TierCreds::default()).await.err().expect("edit requires a configured tier");
    assert!(error.to_string().to_lowercase().contains("not found"), "{error:#}");
    let error = manager.verify(&Ctx::background(), "MISSING").await.err().expect("verify requires a configured tier");
    assert!(error.to_string().to_lowercase().contains("not found"), "{error:#}");
    manager.remove_entries(&Ctx::background(), "MISSING", false).await.unwrap();
    assert!(manager.empty());
}

#[tokio::test]
async fn adding_an_existing_name_keeps_the_stored_tier_and_does_not_build_a_driver() {
    let manager = config_manager();
    manager.tiers.write().insert("COLD".to_string(), s3_tier("COLD"));
    let mut replacement = s3_tier("COLD");
    replacement.s3.as_mut().unwrap().bucket = "replacement".to_string();

    let error = manager.add_entry(&Ctx::background(), replacement, true).await.unwrap_err();
    let error = s3lite_errkit::find::<_, s3lite_types::reloc::usage::AdminError>(&error).expect("duplicate tier name");
    assert_eq!(error.code, crate::ERR_TIER_ALREADY_EXISTS.code);
    assert_eq!(manager.tiers.read()["COLD"].s3.as_ref().unwrap().bucket, "cold");
    assert!(manager.drivercache.read().is_empty());
}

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

fn sweeper_for_test(status: &str) -> crate::ObjSweeper {
    let mut sweeper = crate::new_obj_sweeper("bucket", "object");
    sweeper.set_transition_state(s3lite_types::cmd::TransitionedObject {
        name: "remote-name".to_string(),
        version_id: "remote-version".to_string(),
        tier: "COLD".to_string(),
        status: status.to_string(),
        ..Default::default()
    });
    sweeper
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DriverCall {
    List,
    Put,
    Get,
    Remove,
}

struct UnavailableDriver {
    fail_on: DriverCall,
    calls: Mutex<Vec<DriverCall>>,
}

impl UnavailableDriver {
    fn record(&self, call: DriverCall) -> anyhow::Result<()> {
        self.calls.lock().unwrap().push(call);
        if call == self.fail_on {
            anyhow::bail!("tier operation {call:?} unavailable");
        }
        Ok(())
    }
}

#[async_trait]
impl WarmBackend for UnavailableDriver {
    async fn put(
        &self,
        object: &str,
        mut reader: Box<dyn tokio::io::AsyncRead + Unpin + Send>,
        _length: i64,
    ) -> anyhow::Result<s3lite_ports::cmd::RemoteVersionID> {
        assert_eq!(object, "probeobject");
        let mut payload = Vec::new();
        reader.read_to_end(&mut payload).await?;
        assert_eq!(payload, b"s3.lite!");
        self.record(DriverCall::Put)?;
        Ok(s3lite_ports::cmd::RemoteVersionID("probe-version".into()))
    }

    async fn put_with_meta(
        &self,
        _object: &str,
        _reader: Box<dyn tokio::io::AsyncRead + Unpin + Send>,
        _length: i64,
        _metadata: std::collections::HashMap<String, String>,
    ) -> anyhow::Result<s3lite_ports::cmd::RemoteVersionID> {
        panic!("the probe writes using the ordinary put method")
    }

    async fn get_value(
        &self,
        object: &str,
        version: s3lite_ports::cmd::RemoteVersionID,
        _options: s3lite_ports::cmd::WarmBackendGetOpts,
    ) -> anyhow::Result<Box<dyn tokio::io::AsyncRead + Unpin + Send>> {
        assert_eq!(object, "probeobject");
        assert!(version.0.is_empty());
        self.record(DriverCall::Get)?;
        Ok(Box::new(Cursor::new(b"s3.lite!")))
    }

    async fn remove_entries(&self, object: &str, version: s3lite_ports::cmd::RemoteVersionID) -> anyhow::Result<()> {
        assert_eq!(object, "probeobject");
        assert_eq!(version.0, "probe-version");
        self.record(DriverCall::Remove)
    }

    async fn in_use(&self) -> anyhow::Result<bool> {
        self.record(DriverCall::List)?;
        Ok(false)
    }
}

fn install_faulting_driver(manager: &crate::TierConfigMgr, fail_on: DriverCall) -> Arc<UnavailableDriver> {
    let driver = Arc::new(UnavailableDriver {
        fail_on,
        calls: Mutex::new(Vec::new()),
    });
    manager.tiers.write().insert("COLD".into(), s3_tier("COLD"));
    manager.drivercache.write().insert("COLD".into(), driver.clone());
    driver
}

#[tokio::test]
async fn a_listing_failure_keeps_the_cached_tier_until_forced_removal() {
    let manager = config_manager();
    let driver = install_faulting_driver(&manager, DriverCall::List);
    let expected: Arc<dyn WarmBackend> = driver.clone();
    let saved = manager.bytes().unwrap();
    let ctx = Ctx::background();
    let error = manager.remove_entries(&ctx, "COLD", false).await.unwrap_err();
    assert_eq!(error.to_string(), "tier operation List unavailable");
    assert_eq!(manager.bytes().unwrap(), saved);
    assert!(Arc::ptr_eq(&manager.get_driver(&ctx, "COLD").await.unwrap(), &expected));
    assert_eq!(*driver.calls.lock().unwrap(), [DriverCall::List]);

    manager.remove_entries(&ctx, "COLD", true).await.unwrap();
    assert!(manager.empty());
    assert!(manager.drivercache.read().is_empty());
    assert_eq!(*driver.calls.lock().unwrap(), [DriverCall::List]);
}

#[tokio::test]
async fn verification_reports_the_failed_probe_step_and_preserves_the_cached_driver() {
    use s3lite_ports::cmd::{TIER_DELETE, TIER_GET, TIER_PUT, TierPermErr};

    let ctx = Ctx::background();
    for (step, op, calls) in [
        (DriverCall::Put, TIER_PUT, &[DriverCall::Put][..]),
        (
            DriverCall::Get,
            TIER_GET,
            &[DriverCall::Put, DriverCall::Get, DriverCall::Remove],
        ),
        (
            DriverCall::Remove,
            TIER_DELETE,
            &[DriverCall::Put, DriverCall::Get, DriverCall::Remove],
        ),
    ] {
        let manager = config_manager();
        let driver = install_faulting_driver(&manager, step);
        let expected: Arc<dyn WarmBackend> = driver.clone();
        let saved = manager.bytes().unwrap();
        let error = manager.verify(&ctx, "COLD").await.unwrap_err();
        let problem = error.downcast_ref::<TierPermErr>().unwrap();
        assert_eq!(problem.op, op);
        assert_eq!(problem.err.to_string(), format!("tier operation {step:?} unavailable"));
        assert_eq!(driver.calls.lock().unwrap().as_slice(), calls);
        assert_eq!(manager.bytes().unwrap(), saved);
        assert!(Arc::ptr_eq(&manager.get_driver(&ctx, "COLD").await.unwrap(), &expected));
    }
}

#[tokio::test]
async fn initialize_with_an_invalid_config_keeps_the_last_good_tier_and_refresh_stamp() {
    use tier_config_layer_fixture::ConfigLayer;

    let manager = Arc::new(config_manager());
    let expected: Arc<dyn WarmBackend> = install_faulting_driver(&manager, DriverCall::List);
    let before = manager.bytes().unwrap();
    let last_refresh = Timestamp::from_secs_nanos(1_700_000_000, 7);
    *manager.last_refreshed_at.write() = last_refresh;
    let invalid = ConfigLayer(TierConfigStore::read_only(
        SysDirs::standard(),
        Some(vec![1, 0, 7, 0, 0x80]),
    ));
    let ctx = Ctx::background();
    let error = manager.clone().initialize(&ctx, Arc::new(invalid)).await.unwrap_err();
    assert_eq!(error.to_string(), "tierConfigInit: unknown version: 7");
    assert_eq!(manager.refreshed_at(), last_refresh);
    assert_eq!(manager.bytes().unwrap(), before);
    assert!(Arc::ptr_eq(&manager.get_driver(&ctx, "COLD").await.unwrap(), &expected));
}
