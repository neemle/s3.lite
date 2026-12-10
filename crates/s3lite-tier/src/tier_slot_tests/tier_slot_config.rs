use super::*;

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

pub(super) fn config_manager() -> crate::TierConfigMgr {
    let app: &'static s3lite_service_core::cmd::AppState = Box::leak(Box::new(s3lite_service_core::cmd::AppState::new()));
    crate::new_tier_config_mgr(&app.repl, app.host_ports())
}

pub(super) fn s3_tier(name: &str) -> admin::TierConfig {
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
