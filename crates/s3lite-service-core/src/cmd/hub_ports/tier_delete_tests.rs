use super::*;
use s3lite_ports::cmd::WarmBackendGetOpts;
use std::collections::HashMap;
use tokio::io::AsyncRead;

#[derive(Default)]
struct ArchiveBackend {
    deleted: parking_lot::Mutex<Vec<(String, String)>>,
}

#[async_trait::async_trait]
impl WarmBackend for ArchiveBackend {
    async fn put(&self, _: &str, _: Box<dyn AsyncRead + Unpin + Send>, _: i64) -> Result<RemoteVersionID> {
        unreachable!("remote tier deletion does not upload")
    }
    async fn put_with_meta(&self, _: &str, _: Box<dyn AsyncRead + Unpin + Send>, _: i64, _: HashMap<String, String>) -> Result<RemoteVersionID> {
        unreachable!("remote tier deletion does not upload")
    }
    async fn get_value(&self, _: &str, _: RemoteVersionID, _: WarmBackendGetOpts) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        unreachable!("remote tier deletion does not download")
    }
    async fn remove_entries(&self, object: &str, version: RemoteVersionID) -> Result<()> {
        self.deleted.lock().push((object.into(), version.0));
        Ok(())
    }
    async fn in_use(&self) -> Result<bool> {
        unreachable!("deleting a version does not verify the tier")
    }
}

struct Archive(Arc<ArchiveBackend>);
crate::impl_hub_any!(Archive);

#[async_trait::async_trait]
impl TierLookup for Archive {
    fn empty(&self) -> bool { false }
    fn tier_type(&self, _: &str) -> String { "s3".into() }
    fn list_tiers(&self) -> Vec<admin_types::TierConfig> { unreachable!() }
    fn is_tier_valid(&self, tier: &str) -> bool { tier == "ARCHIVE" }

    async fn get_driver(&self, _: &Ctx, tier: &str) -> Result<Arc<dyn WarmBackend>> {
        if self.is_tier_valid(tier) {
            Ok(self.0.clone())
        } else {
            Err(ERR_TIER_NOT_FOUND.clone().into())
        }
    }
}

#[async_trait::async_trait]
impl TierConfigEditing for Archive {
    async fn add_entry(&self, _: &Ctx, _: admin_types::TierConfig, _: bool) -> Result<()> { unreachable!() }
    async fn edit(&self, _: &Ctx, _: &str, _: admin_types::TierCreds) -> Result<()> { unreachable!() }
    async fn remove_entries(&self, _: &Ctx, _: &str, _: bool) -> Result<()> { unreachable!() }
    async fn verify(&self, _: &Ctx, _: &str) -> Result<()> { unreachable!() }
    async fn save(&self, _: &Ctx, _: &dyn ObjectLayer) -> Result<()> { unreachable!() }
}

#[async_trait::async_trait]
impl TierConfigReloading for Archive {
    async fn reload(&self, _: &Ctx, _: &dyn ObjectLayer) -> Result<()> { unreachable!() }
    fn refreshed_at(&self) -> Timestamp { Timestamp::default() }
    async fn initialize(self: Arc<Self>, _: &Ctx, _: Arc<dyn ObjectLayer>) -> Result<()> { unreachable!() }
}

#[tokio::test]
async fn tier_cleanup_deletes_the_remote_version_only_from_the_configured_tier() {
    let tiers = TiersState::new();
    let backend = Arc::new(ArchiveBackend::default());
    tiers.tier_config_mgr.svc_set(Some(Arc::new(Archive(backend.clone()))));
    let ctx = Ctx::background();
    let key = "remote/8fd/existing-object";
    let version = "remote-version-id";

    let error = delete_object_from_remote_tier(&tiers, &ctx, key, version, "REMOVED").await.unwrap_err();
    assert_eq!(error.to_string(), ERR_TIER_NOT_FOUND.to_string());
    assert!(backend.deleted.lock().is_empty());

    delete_object_from_remote_tier(&tiers, &ctx, key, version, "ARCHIVE").await.unwrap();
    assert_eq!(*backend.deleted.lock(), [(key.to_owned(), version.to_owned())]);
}
