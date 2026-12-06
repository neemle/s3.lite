use super::target_admin_tests::{ARN, RemoteBucket, SOURCE, registry, target};
use crate::domain::policy;
use crate::internal::bucket::{cors, encryption, lifecycle, object::lock, replication, versioning};
use crate::internal::event;
use crate::prelude::*;
use crate::s3_client::pkg::tags;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;

#[derive(Default)]
pub(super) struct BucketDocuments {
    replication: Option<Arc<replication::Config>>,
    targets: Option<Arc<admin_types::BucketTargets>>,
}

s3lite_service_core::impl_hub_any!(BucketDocuments);

#[async_trait::async_trait]
impl BucketConfigDocuments for BucketDocuments {
    async fn get_bucket_policy(&self, _: &str) -> Result<(Arc<policy::BucketPolicy>, Timestamp)> {
        panic!("replication does not read the bucket policy")
    }
    async fn get_tagging_config(&self, _: &str) -> Result<(Arc<tags::Tags>, Timestamp)> {
        panic!("replication does not read bucket tags")
    }
    async fn get_sse_config(&self, _: &str) -> Result<(Arc<encryption::BucketSSEConfig>, Timestamp)> {
        panic!("replication does not read the bucket encryption document")
    }
    async fn get_cors_config_xml(&self, _: &str) -> Result<(Vec<u8>, Timestamp)> {
        panic!("replication does not read CORS")
    }
    fn get_resident_cors_config(&self, _: &str) -> Result<(Arc<cors::Config>, Timestamp)> {
        panic!("replication does not read CORS")
    }
}

#[async_trait::async_trait]
impl BucketConfigRules for BucketDocuments {
    async fn get_lifecycle_config(&self, _: &str) -> Result<(Arc<lifecycle::Lifecycle>, Timestamp)> {
        panic!("target refresh does not read lifecycle rules")
    }
    async fn get_notification_config(&self, _: &str) -> Result<Option<Arc<event::Config>>> {
        panic!("target refresh does not read notification rules")
    }
    async fn get_object_lock_config(&self, _: &str) -> Result<(Arc<lock::Config>, Timestamp)> {
        panic!("target refresh does not read object lock")
    }
    async fn get_versioning_config(&self, _: &str) -> Result<(Option<Arc<versioning::Versioning>>, Timestamp)> {
        panic!("target refresh does not read bucket versioning")
    }
    async fn get_quota_config(&self, _: &Ctx, _: &str) -> Result<(Option<Arc<admin_types::BucketQuota>>, Timestamp)> {
        panic!("target refresh does not read bucket quotas")
    }
}

#[async_trait::async_trait]
impl BucketReplicationSources for BucketDocuments {
    async fn get_replication_config(&self, _: &Ctx, bucket: &str) -> Result<(Arc<replication::Config>, Timestamp)> {
        self.replication.clone().map(|cfg| (cfg, Timestamp::default())).ok_or_else(|| {
            BucketReplicationConfigNotFound { bucket: bucket.into(), ..Default::default() }.into()
        })
    }
    async fn get_bucket_targets_config(&self, bucket: &str) -> Result<Arc<admin_types::BucketTargets>> {
        self.targets.clone().ok_or_else(|| {
            BucketRemoteTargetNotFound { bucket: bucket.into(), ..Default::default() }.into()
        })
    }
    async fn get_config_from_disk(&self, _: &Ctx, _: &str) -> Result<BucketMetadata> {
        panic!("metadata is served through the bucket configuration port")
    }
    async fn created_at(&self, _: &str) -> Result<Timestamp> {
        panic!("target refresh does not use the bucket creation date")
    }
}

#[async_trait::async_trait]
impl BucketConfigUpdates for BucketDocuments {
    async fn update(&self, _: &Ctx, _: &str, _: &str, _: Vec<u8>) -> Result<Timestamp> {
        panic!("target refresh does not write metadata")
    }
    async fn delete(&self, _: &Ctx, _: &str, _: &str) -> Result<Timestamp> {
        panic!("target refresh does not delete metadata")
    }
    async fn update_and_parse_metadata(
        &self, _: &Ctx, _: BucketConfigChange<'_>,
    ) -> (BucketMetadataUpdate, Option<Error>) {
        panic!("target refresh does not update metadata")
    }
    async fn update_expiry_lc_config(&self, _: &Ctx, _: &str, _: Option<&str>, _: Timestamp) -> Result<()> {
        panic!("target refresh does not update the lifecycle rules")
    }
}

#[async_trait::async_trait]
impl BucketMetadataStore for BucketDocuments {
    async fn save_metadata(&self, _: &Ctx, _: &Arc<dyn ObjectLayer>, _: &mut BucketMetadata) -> Result<()> {
        panic!("target refresh does not write metadata")
    }
    fn set(&self, _: &str, _: BucketMetadata) {
        panic!("target refresh does not overwrite metadata")
    }
    fn get_value(&self, _: &str) -> (BucketMetadata, Result<()>) {
        panic!("replication asks for only the configuration it uses")
    }
}

#[async_trait::async_trait]
impl BucketMetadataRegistry for BucketDocuments {
    async fn initialize(self: Arc<Self>, _: &Ctx, _: Vec<String>, _: Option<Arc<dyn ObjectLayer>>) -> Result<()> {
        panic!("target refresh does not initialize metadata")
    }
    fn initialized(&self) -> bool {
        true
    }
    fn remove_entries(&self, _: &[String]) {
        panic!("target removal does not remove a bucket's metadata")
    }
    fn count(&self) -> usize {
        panic!("target refresh does not enumerate buckets")
    }
}

impl BucketMetadataRefresh for BucketDocuments {
    fn reset(&self) {
        panic!("target refresh does not clear bucket metadata")
    }
}

fn rule_for(arn: &str) -> replication::Rule {
    replication::Rule {
        status: replication::ENABLED.into(),
        destination: replication::Destination { arn: arn.into(), bucket: "destination".into(), ..Default::default() },
        ..Default::default()
    }
}

#[tokio::test]
async fn a_missing_client_is_loaded_from_bucket_metadata_for_the_next_lookup() {
    let ctx = Ctx::background();
    let registry = Arc::new(registry(&ctx, RemoteBucket::versioned(), true));
    let metadata = BucketDocuments {
        targets: Some(Arc::new(admin_types::BucketTargets { targets: vec![target()] })),
        ..Default::default()
    };
    registry.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(metadata)));
    registry.repl.bucket_target_sys.svc_set(Some(registry.clone()));
    assert!(registry.get_remote_target_client(SOURCE, ARN).is_none());
    assert!(registry.is_reloading_target(SOURCE, ARN));

    wait_for_refresh(&registry).await;

    let client = registry.get_remote_target_client(SOURCE, ARN).unwrap();
    assert_eq!(client.arn, ARN);
    assert_eq!(registry.list_bucket_targets(&ctx, SOURCE).unwrap().targets.len(), 1);
    ctx.cancel();
}

#[tokio::test]
async fn failed_target_refresh_finishes_without_registering_a_client() {
    let ctx = Ctx::background();
    let registry = Arc::new(registry(&ctx, RemoteBucket::versioned(), true));
    registry.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(BucketDocuments::default())));
    registry.repl.bucket_target_sys.svc_set(Some(registry.clone()));
    assert!(registry.get_remote_target_client(SOURCE, ARN).is_none());
    assert!(registry.get_remote_target_client(SOURCE, ARN).is_none());

    wait_for_refresh(&registry).await;

    assert!(!registry.is_reloading_target(SOURCE, ARN));
    assert_eq!(registry.arn_errs_map.lock()[ARN].count, 3);
    assert!(registry.arn_remotes_map.lock().is_empty());
    ctx.cancel();
}

async fn wait_for_refresh(registry: &super::BucketTargetSys) {
    tokio::time::timeout(Duration::from_secs(1), async {
        while registry.is_reloading_target(SOURCE, ARN) {
            tokio::task::yield_now().await;
        }
    }).await.expect("the metadata refresh should finish");
}

#[tokio::test]
async fn a_target_referenced_by_the_bucket_configuration_cannot_be_removed() {
    let ctx = Ctx::background();
    let registry = registry(&ctx, RemoteBucket::versioned(), true);
    let admin: &dyn RemoteTargetAdministration = &registry;
    let target = target();
    let docs = BucketDocuments {
        replication: Some(Arc::new(replication::Config { rules: vec![rule_for(ARN)], ..Default::default() })),
        ..Default::default()
    };
    registry.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(docs)));
    assert!(registry.refuse_removal_in_use(&ctx, SOURCE, ARN).await.is_ok());
    admin.update_all_targets(SOURCE, Some(&admin_types::BucketTargets { targets: vec![target.clone()] }));
    let error = admin.remove_target(&ctx, SOURCE, ARN).await.unwrap_err();
    assert_eq!(error.downcast_ref::<BucketRemoteRemoveDisallowed>().unwrap().bucket, SOURCE);
    assert!(registry.arn_remotes_map.lock().contains_key(ARN));
    let other = "arn:s3lite:replication:us-east-1:other-id:other-destination";
    assert!(registry.refuse_removal_in_use(&ctx, SOURCE, other).await.is_ok());

    registry.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(BucketDocuments::default())));
    admin.remove_target(&ctx, SOURCE, ARN).await.unwrap();
    assert!(registry.arn_remotes_map.lock().is_empty());
    assert!(registry.list_bucket_targets(&ctx, SOURCE).unwrap().targets.is_empty());
    ctx.cancel();
}

#[tokio::test]
async fn removing_an_invalid_or_unknown_target_preserves_the_catalog() {
    let ctx = Ctx::background();
    let registry = registry(&ctx, RemoteBucket::versioned(), true);
    registry.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(BucketDocuments::default())));
    registry.update_all_targets(SOURCE, Some(&admin_types::BucketTargets { targets: vec![target()] }));

    for invalid in ["", "invalid ARN"] {
        let error = registry.remove_target(&ctx, SOURCE, invalid).await.unwrap_err();
        assert_eq!(error.downcast_ref::<BucketRemoteArnInvalid>().unwrap().bucket, SOURCE);
    }
    let missing = registry.remove_target(&ctx, "missing-source", ARN).await.unwrap_err();
    assert_eq!(missing.downcast_ref::<BucketRemoteTargetNotFound>().unwrap().bucket, "missing-source");
    let other = "arn:s3lite:legacy:us-east-1:remote-id:destination";
    let error = registry.remove_target(&ctx, SOURCE, other).await.unwrap_err();
    assert_eq!(error.downcast_ref::<BucketRemoteTargetNotFound>().unwrap().bucket, SOURCE);
    assert!(registry.arn_remotes_map.lock().contains_key(ARN));
    ctx.cancel();
}
