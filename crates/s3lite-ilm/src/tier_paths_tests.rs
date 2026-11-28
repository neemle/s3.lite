use crate::cmd::{
    ObjectLayer, ObjectOptions, TierConfigEditing, TierConfigReloading, TierLookup,
    TransitionedObjectRead, validate_transition_tier,
};
use crate::expiry_paths_tests::{KEY, app, object};
use anyhow::{Result, anyhow};
use async_trait::async_trait;
use s3lite_admin_types::{TierConfig, TierCreds};
use s3lite_bucket_rules::internal::bucket::{lifecycle, versioning};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{RemoteVersionID, WarmBackendGetOpts};
use s3lite_ports::ports::{object::ObjectRef, tier::WarmBackend};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{HTTPRangeSpec, ObjectInfo, parse_request_range_spec};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncReadExt};

#[derive(Default)]
struct ColdTier {
    reads: Mutex<Vec<(String, String, i64, i64)>>,
    unavailable: bool,
}

type TierReader = Box<dyn AsyncRead + Unpin + Send>;

#[async_trait]
impl WarmBackend for ColdTier {
    async fn put(&self, _: &str, _: TierReader, _: i64) -> Result<RemoteVersionID> { unreachable!() }
    async fn put_with_meta(&self, _: &str, _: TierReader, _: i64, _: HashMap<String, String>)
        -> Result<RemoteVersionID> { unreachable!() }

    async fn get_value(&self, key: &str, revision: RemoteVersionID, options: WarmBackendGetOpts) -> Result<TierReader> {
        let start = options.start_offset;
        let count = options.length;
        self.reads.lock().unwrap().push((key.into(), revision.0, start, count));
        if self.unavailable {
            return Err(anyhow!("archive temporarily offline"));
        }
        let data = b"abcdefgh";
        Ok(Box::new(std::io::Cursor::new(data[start as usize..(start + count) as usize].to_vec())))
    }

    async fn remove_entries(&self, _: &str, _: RemoteVersionID) -> Result<()> { unreachable!() }
    async fn in_use(&self) -> Result<bool> { unreachable!() }
}

struct TierRegistry(Arc<ColdTier>);
s3lite_service_core::impl_hub_any!(TierRegistry);

#[async_trait]
impl TierLookup for TierRegistry {
    fn empty(&self) -> bool { false }
    fn tier_type(&self, _: &str) -> String { unreachable!() }
    fn list_tiers(&self) -> Vec<TierConfig> { unreachable!() }
    fn is_tier_valid(&self, name: &str) -> bool { name == "COLD" }
    async fn get_driver(&self, _: &Ctx, name: &str) -> Result<Arc<dyn WarmBackend>> {
        if self.is_tier_valid(name) {
            return Ok(self.0.clone());
        }
        Err(anyhow!("tier {name} is missing"))
    }
}

#[async_trait]
impl TierConfigEditing for TierRegistry {
    async fn add_entry(&self, _: &Ctx, _: TierConfig, _: bool) -> Result<()> { unreachable!() }
    async fn edit(&self, _: &Ctx, _: &str, _: TierCreds) -> Result<()> { unreachable!() }
    async fn remove_entries(&self, _: &Ctx, _: &str, _: bool) -> Result<()> { unreachable!() }
    async fn verify(&self, _: &Ctx, _: &str) -> Result<()> { unreachable!() }
    async fn save(&self, _: &Ctx, _: &dyn ObjectLayer) -> Result<()> { unreachable!() }
}

#[async_trait]
impl TierConfigReloading for TierRegistry {
    async fn reload(&self, _: &Ctx, _: &dyn ObjectLayer) -> Result<()> { unreachable!() }
    fn refreshed_at(&self) -> Timestamp { unreachable!() }
    async fn initialize(self: Arc<Self>, _: &Ctx, _: Arc<dyn ObjectLayer>) -> Result<()> { unreachable!() }
}

fn archived(tier: &str) -> ObjectInfo {
    let mut object = ObjectInfo { size: 8, ..object() };
    object.transitioned_object.tier = tier.into();
    object.transitioned_object.name = "archived-key".into();
    object.transitioned_object.version_id = "remote-version".into();
    object.transitioned_object.status = lifecycle::TRANSITION_COMPLETE.into();
    object
}

fn read<'a>(app: &'static crate::AppState, ctx: &'a Ctx, info: &'a ObjectInfo,
    range: Option<&'a HTTPRangeSpec>, headers: &'a http::HeaderMap) -> TransitionedObjectRead<'a> {
    TransitionedObjectRead {
        config: app.host_ports(), tiers: &app.tiers, ctx, object: ObjectRef::new("archive", KEY),
        range, headers, info, options: ObjectOptions::default(),
    }
}

#[tokio::test]
async fn a_ranged_tier_read_gets_the_matching_remote_revision_and_byte_span() {
    let (app, _) = app(versioning::ENABLED);
    let tier = Arc::new(ColdTier::default());
    app.tiers.tier_config_mgr.svc_set(Some(Arc::new(TierRegistry(tier.clone()))));
    let range = parse_request_range_spec("bytes=2-4").unwrap();
    let ctx = Ctx::background();
    let headers = http::HeaderMap::new();
    let info = archived("COLD");
    let mut opened = read(app, &ctx, &info, Some(&range), &headers).open().await.unwrap();
    let mut data = Vec::new();
    opened.reader.read_to_end(&mut data).await.unwrap();
    opened.close().unwrap();
    assert_eq!(data, b"cde");
    assert_eq!(*tier.reads.lock().unwrap(), [("archived-key".into(), "remote-version".into(), 2, 3)]);
}

#[tokio::test]
async fn a_tier_read_distinguishes_invalid_range_missing_tier_and_backend_failure() {
    let (app, _) = app(versioning::ENABLED);
    let tier = Arc::new(ColdTier { unavailable: true, ..Default::default() });
    app.tiers.tier_config_mgr.svc_set(Some(Arc::new(TierRegistry(tier.clone()))));
    let ctx = Ctx::background();
    let headers = http::HeaderMap::new();
    let missing = archived("UNKNOWN");
    let error = read(app, &ctx, &missing, None, &headers).open().await.err().unwrap();
    assert!(error.to_string().contains("transition storage class not configured"));
    let info = archived("COLD");
    let invalid = parse_request_range_spec("bytes=20-30").unwrap();
    assert!(read(app, &ctx, &info, Some(&invalid), &headers).open().await.is_err());
    assert!(tier.reads.lock().unwrap().is_empty());
    let error = read(app, &ctx, &info, None, &headers).open().await.err().unwrap();
    assert_eq!(error.to_string(), "archive temporarily offline");
    assert_eq!(tier.reads.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_lifecycle_rule_can_use_a_configured_tier_and_rejects_an_unknown_noncurrent_tier() {
    let (app, _) = app(versioning::ENABLED);
    app.tiers.tier_config_mgr.svc_set(Some(Arc::new(TierRegistry(Arc::new(ColdTier::default())))));
    let config = |tier: &str| {
        let xml = format!("<LifecycleConfiguration><Rule><ID>archive</ID><Status>Enabled</Status>\
            <Filter><Prefix>reports/</Prefix></Filter><Transition><Days>10</Days><StorageClass>COLD</StorageClass>\
            </Transition><NoncurrentVersionTransition><NoncurrentDays>7</NoncurrentDays>\
            <StorageClass>{tier}</StorageClass></NoncurrentVersionTransition></Rule></LifecycleConfiguration>");
        lifecycle::parse_lifecycle_config(xml.as_bytes()).unwrap()
    };
    assert!(validate_transition_tier(&app.tiers.tier_config_mgr, &config("COLD")).await.is_ok());
    let error = validate_transition_tier(&app.tiers.tier_config_mgr, &config("UNKNOWN")).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &crate::LifecycleError::InvalidStorageClass));
}
