use crate::cmd::*;
use anyhow::{Error, Result, anyhow};
use async_trait::async_trait;
use s3lite_bucket_rules::internal::bucket::{cors, encryption, lifecycle, object::lock, replication, versioning};
use s3lite_ctx::Ctx;
use s3lite_policy::domain::policy;
use s3lite_s3client::pkg::tags;
use s3lite_time::Timestamp;
use std::sync::Arc;

#[derive(Default)]
pub(crate) struct LifecycleMetadata {
    pub(crate) lifecycle: Option<lifecycle::Lifecycle>,
}

s3lite_service_core::impl_hub_any!(LifecycleMetadata);

#[async_trait]
impl BucketConfigRules for LifecycleMetadata {
    async fn get_lifecycle_config(&self, _: &str) -> Result<(Arc<lifecycle::Lifecycle>, Timestamp)> {
        self.lifecycle.clone().map(|config| (Arc::new(config), Timestamp::default()))
            .ok_or_else(|| anyhow!("lifecycle configuration unavailable"))
    }

    async fn get_notification_config(&self, _: &str) -> Result<Option<Arc<internal::event::Config>>> {
        Ok(None)
    }

    async fn get_object_lock_config(&self, _: &str) -> Result<(Arc<lock::Config>, Timestamp)> { unreachable!() }
    async fn get_versioning_config(&self, _: &str) -> Result<(Option<Arc<versioning::Versioning>>, Timestamp)> {
        unreachable!()
    }

    async fn get_quota_config(&self, _: &Ctx, _: &str) -> Result<(Option<Arc<admin_types::BucketQuota>>, Timestamp)> {
        unreachable!()
    }
}

#[async_trait]
impl BucketReplicationSources for LifecycleMetadata {
    async fn get_replication_config(&self, _: &Ctx, _: &str) -> Result<(Arc<replication::Config>, Timestamp)> {
        unreachable!()
    }

    async fn get_bucket_targets_config(&self, _: &str) -> Result<Arc<admin_types::BucketTargets>> { unreachable!() }
    async fn get_config_from_disk(&self, _: &Ctx, _: &str) -> Result<BucketMetadata> { unreachable!() }
    async fn created_at(&self, _: &str) -> Result<Timestamp> { unreachable!() }
}

#[async_trait]
impl BucketConfigDocuments for LifecycleMetadata {
    async fn get_bucket_policy(&self, _: &str) -> Result<(Arc<policy::BucketPolicy>, Timestamp)> { unreachable!() }
    async fn get_tagging_config(&self, _: &str) -> Result<(Arc<tags::Tags>, Timestamp)> { unreachable!() }
    async fn get_sse_config(&self, _: &str) -> Result<(Arc<encryption::BucketSSEConfig>, Timestamp)> { unreachable!() }
    async fn get_cors_config_xml(&self, _: &str) -> Result<(Vec<u8>, Timestamp)> { unreachable!() }
    fn get_resident_cors_config(&self, _: &str) -> Result<(Arc<cors::Config>, Timestamp)> { unreachable!() }
}

#[async_trait]
impl BucketConfigUpdates for LifecycleMetadata {
    async fn update(&self, _: &Ctx, _: &str, _: &str, _: Vec<u8>) -> Result<Timestamp> { unreachable!() }
    async fn delete(&self, _: &Ctx, _: &str, _: &str) -> Result<Timestamp> { unreachable!() }
    async fn update_and_parse_metadata(&self, _: &Ctx, _: BucketConfigChange<'_>)
        -> (BucketMetadataUpdate, Option<Error>) {
        unreachable!()
    }

    async fn update_expiry_lc_config(&self, _: &Ctx, _: &str, _: Option<&str>, _: Timestamp) -> Result<()> {
        unreachable!()
    }
}

#[async_trait]
impl BucketMetadataStore for LifecycleMetadata {
    async fn save_metadata(&self, _: &Ctx, _: &Arc<dyn ObjectLayer>, _: &mut BucketMetadata) -> Result<()> {
        unreachable!()
    }

    fn set(&self, _: &str, _: BucketMetadata) { unreachable!() }
    fn get_value(&self, _: &str) -> (BucketMetadata, Result<()>) { unreachable!() }
}

#[async_trait]
impl BucketMetadataRegistry for LifecycleMetadata {
    async fn initialize(self: Arc<Self>, _: &Ctx, _: Vec<String>, _: Option<Arc<dyn ObjectLayer>>) -> Result<()> {
        unreachable!()
    }

    fn initialized(&self) -> bool { true }
    fn remove_entries(&self, _: &[String]) { unreachable!() }
    fn count(&self) -> usize { unreachable!() }
}

impl BucketMetadataRefresh for LifecycleMetadata {
    fn reset(&self) { unreachable!() }
}

#[tokio::test]
async fn immediate_transition_is_queued_only_for_a_version_that_matches_the_bucket_rule() {
    use crate::expiry_paths_tests::{app, object, REVISION};
    use s3lite_types::reloc::ilm::LC_EVENT_SRC_S3_COPY_OBJECT;

    let (app, _) = app(versioning::ENABLED);
    let state = new_transition_state(Ctx::background(), app);
    app.ilm.set_transition_state(state.clone());
    app.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(LifecycleMetadata::default())));
    let latest = ObjectInfo { is_latest: true, ..object() };
    enqueue_transition_immediate(&app.ilm, latest.clone(), LC_EVENT_SRC_S3_COPY_OBJECT).await;
    assert_eq!(state.pending_tasks(), 0);

    let xml = b"<LifecycleConfiguration><Rule><ID>archive-reports</ID><Status>Enabled</Status>\
        <Filter><Prefix>reports/</Prefix></Filter><Transition><Days>3</Days><StorageClass>COLD</StorageClass>\
        </Transition></Rule></LifecycleConfiguration>";
    let config = lifecycle::parse_lifecycle_config(&xml[..]).unwrap();
    app.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(LifecycleMetadata { lifecycle: Some(config) })));
    let fetched = app.ilm.lifecycle_sys.svc_get().unwrap().get_value("archive").await.unwrap();
    assert_eq!(fetched.rules[0].id, "archive-reports");
    let excluded = ObjectInfo { name: "uploads/new.csv".into(), ..latest.clone() };
    enqueue_transition_immediate(&app.ilm, excluded, LC_EVENT_SRC_S3_COPY_OBJECT).await;
    assert_eq!(state.pending_tasks(), 0);
    let directory = ObjectInfo { name: "reports/directory/".into(), is_dir: true, ..latest.clone() };
    enqueue_transition_immediate(&app.ilm, directory, LC_EVENT_SRC_S3_COPY_OBJECT).await;
    assert_eq!(state.pending_tasks(), 0);
    enqueue_transition_immediate(&app.ilm, latest, LC_EVENT_SRC_S3_COPY_OBJECT).await;
    let queued = state.transition_ch_rx.lock().await.try_recv().unwrap();
    assert_eq!(queued.obj_info.version_id, REVISION);
    assert_eq!(queued.event.storage_class, "COLD");
    assert_eq!(queued.event.rule_id, "archive-reports");
}

#[tokio::test]
async fn lifecycle_trace_includes_the_object_and_version_with_the_node_and_error() {
    use crate::expiry_paths_tests::{KEY, REVISION, app, object};
    let (app, _) = app(versioning::ENABLED);
    *app.cells.rt.local_node_name.write() = "local:9000".into();
    let (tx, mut traces) = tokio::sync::mpsc::channel(1);
    let done = tokio_util::sync::CancellationToken::new();
    app.tele.trace.subscribe(admin_types::TRACE_ILM, tx, done.clone(), None).unwrap();
    let record = app.ilm.lifecycle_sys().trace(object());
    record("expiry", None, Some(&anyhow!("history unavailable")));
    let trace = traces.try_recv().unwrap();
    assert_eq!(trace.path, format!("archive/{KEY}"));
    assert_eq!(trace.custom["version-id"], REVISION);
    assert_eq!(trace.node_name, "local:9000");
    assert_eq!(trace.error, "history unavailable");
    done.cancel();
}
