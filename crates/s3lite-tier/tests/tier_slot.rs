//! The slot of the tier manager: the concrete manager is read back through it, and a slot that is empty or holds another type panics.
use async_trait::async_trait;
use s3lite_admin_types as admin;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_state::Svc;
use s3lite_tier::{TierConfigEditing, TierConfigReloading, TierLookup, TierManagerHandle, TierSlot};
use s3lite_time::Timestamp;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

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
