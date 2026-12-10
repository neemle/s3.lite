use super::*;
use crate::object_version_revision_tests::object_info;
use crate::restore_generation_tests::{erasure_set, erasure_set_with_version, missing_version, object_upload::hello_body};
use s3lite_ctx::Ctx;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_time::Timestamp;
use std::io::Cursor;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};
use tokio::io::{AsyncRead, AsyncReadExt};

mod outcomes;
mod upload_failures;

type Reader = Box<dyn AsyncRead + Unpin + Send>;

struct UploadedObject {
    name: String,
    bytes: Vec<u8>,
    metadata: HashMap<String, String>,
}

#[derive(Default)]
struct MemoryTier {
    refuse_upload: bool,
    // A tier whose stream breaks mid-body keeps the bytes it actually received.
    partial_upload: bool,
    objects: Mutex<Vec<UploadedObject>>,
}

#[async_trait::async_trait]
impl WarmBackend for MemoryTier {
    async fn put(&self, _: &str, _: Reader, _: i64) -> Result<RemoteVersionID> {
        panic!("the transition uses the metadata-aware tier put")
    }

    async fn put_with_meta(&self, object: &str, mut reader: Reader, length: i64, metadata: HashMap<String, String>) -> Result<RemoteVersionID> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        if !self.partial_upload {
            assert_eq!(bytes.len() as i64, length);
        }
        if self.refuse_upload {
            return Err(anyhow!("the remote tier cannot accept writes"));
        }
        self.objects.lock().unwrap().push(UploadedObject { name: object.into(), bytes, metadata });
        Ok(RemoteVersionID("remote-revision-1".into()))
    }

    async fn get_value(&self, name: &str, version: RemoteVersionID, options: WarmBackendGetOpts) -> Result<Reader> {
        assert_eq!(version.0, "remote-revision-1");
        let uploaded = self.objects.lock().unwrap();
        let entry = uploaded.iter().find(|entry| entry.name == name).expect("the transitioned object");
        let start = usize::try_from(options.start_offset).unwrap();
        let end = if options.length == 0 {
            entry.bytes.len()
        } else {
            start + usize::try_from(options.length).unwrap()
        };
        Ok(Box::new(Cursor::new(entry.bytes[start..end].to_vec())))
    }

    async fn remove_entries(&self, _: &str, _: RemoteVersionID) -> Result<()> {
        panic!("the transition does not remove a remote object")
    }

    async fn in_use(&self) -> Result<bool> {
        panic!("this test does not configure the tier")
    }
}

#[derive(Default)]
struct TransitionServices {
    tier: Arc<MemoryTier>,
    events: Mutex<Vec<EventArgs>>,
    // Set once the archive configuration is removed while an archived object is still on the drive.
    tier_removed: AtomicBool,
}

s3lite_service_core::impl_hub_any!(TransitionServices);

#[async_trait::async_trait]
impl TierLookup for TransitionServices {
    fn empty(&self) -> bool { false }
    fn tier_type(&self, name: &str) -> String {
        assert_eq!(name, "archive");
        "s3".into()
    }
    fn list_tiers(&self) -> Vec<admin_types::TierConfig> { panic!("unexpected tier listing") }
    fn is_tier_valid(&self, name: &str) -> bool {
        name == "archive" && !self.tier_removed.load(Ordering::SeqCst)
    }
    async fn get_driver(&self, _: &Ctx, name: &str) -> Result<Arc<dyn WarmBackend>> {
        if !self.is_tier_valid(name) {
            return Err(anyhow!("tier {name} does not exist"));
        }
        Ok(self.tier.clone())
    }
}

#[async_trait::async_trait]
impl TierConfigEditing for TransitionServices {
    async fn add_entry(&self, _: &Ctx, _: admin_types::TierConfig, _: bool) -> Result<()> {
        panic!("unexpected tier configuration change")
    }
    async fn edit(&self, _: &Ctx, _: &str, _: admin_types::TierCreds) -> Result<()> {
        panic!("unexpected tier configuration change")
    }
    async fn remove_entries(&self, _: &Ctx, _: &str, _: bool) -> Result<()> {
        panic!("unexpected tier configuration change")
    }
    async fn verify(&self, _: &Ctx, _: &str) -> Result<()> {
        panic!("unexpected tier verification")
    }
    async fn save(&self, _: &Ctx, _: &dyn ObjectLayer) -> Result<()> {
        panic!("unexpected tier configuration save")
    }
}

#[async_trait::async_trait]
impl TierConfigReloading for TransitionServices {
    async fn reload(&self, _: &Ctx, _: &dyn ObjectLayer) -> Result<()> {
        panic!("unexpected tier configuration reload")
    }
    fn refreshed_at(&self) -> Timestamp { panic!("unexpected refresh time lookup") }
    async fn initialize(self: Arc<Self>, _: &Ctx, _: Arc<dyn ObjectLayer>) -> Result<()> {
        panic!("unexpected tier manager startup")
    }
}

impl NotificationTargets for TransitionServices {
    fn target_list(&self) -> Arc<event::TargetList> { panic!("unexpected notification target listing") }
    fn targets(&self) -> Vec<Arc<dyn event::Target>> { panic!("unexpected notification target listing") }
    fn get_arn_list(&self) -> Vec<String> { panic!("unexpected notification target listing") }
    fn init_bucket_targets(&self) -> Result<()> { panic!("unexpected notification worker startup") }
}

impl NotificationRules for TransitionServices {
    fn set(&self, _: &str, _: &BucketMetadata) { panic!("unexpected notification configuration change") }
    fn add_rules_map(&self, _: &str, _: event::RulesMap) { panic!("unexpected notification configuration change") }
    fn remove_notification(&self, _: &str) { panic!("unexpected notification configuration change") }
    fn remove_all_bucket_targets(&self) { panic!("unexpected notification configuration change") }
    fn deliver_entry(&self, args: EventArgs) { self.events.lock().unwrap().push(args); }
}

fn install_services(set: &ErasureObjects, services: &Arc<TransitionServices>) {
    let deps = &set.deps;
    deps.tiers.tier_config_mgr.svc_set(Some(services.clone()));
    deps.notify.event_notifier.svc_set(Some(services.clone()));
    let lifecycle = new_lifecycle_sys_over(&deps.buckets.bucket_metadata_sys, deps.tele, deps.host);
    deps.ilm.set_lifecycle_sys(Arc::from(lifecycle));
}

mod tier_transition_tests;
