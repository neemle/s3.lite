use super::*;
use crate::cmd::memory_objects_tests::MemoryObjects;
use parking_lot::Mutex;

struct Scheduling {
    storage: Arc<dyn ObjectLayer>,
    expiry: Mutex<Vec<(String, String)>>,
}

#[async_trait::async_trait]
impl ReplicationScheduling for Scheduling {
    async fn enqueue_replication_heal(&self, _: &Ctx, object: ObjectInfo, _: ReplicationConfig, retry_count: i32) -> ReplicateObjectInfo {
        ReplicateObjectInfo { bucket: object.bucket, name: object.name, version_id: object.version_id, retry_count: retry_count.try_into().unwrap(), ..Default::default() }
    }

    fn with_ilm_expiry_replication(&self, _: &Ctx, options: &mut ObjectOptions, bucket: &str, object: &str) {
        assert_eq!((bucket, object), ("records", "january.log"));
        options.set_eval_metadata_fn(Arc::new(|info, error| Box::pin(async move { (info, Default::default(), error) })));
    }

    fn schedule_ilm_expiry_replication(&self, _: &Ctx, objects: Arc<dyn ObjectLayer>, source: &ObjectInfo, deleted: &ObjectInfo) {
        assert!(Arc::ptr_eq(&objects, &self.storage));
        self.expiry.lock().push((source.name.clone(), deleted.version_id.clone()));
    }
}

#[tokio::test]
async fn startup_wires_expiry_callbacks_and_replication_heal_to_the_node_scheduler() {
    let app = Box::leak(Box::new(AppState::new()));
    let ctx = Ctx::background();
    let objects: Arc<dyn ObjectLayer> = Arc::new(MemoryObjects::new("records"));
    let source = ObjectInfo { bucket: "records".into(), name: "january.log".into(), version_id: "written-version".into(), ..Default::default() };
    let expired = ObjectInfo { version_id: "expiry-marker".into(), delete_marker: true, ..Default::default() };
    let mut options = ObjectOptions::default();

    with_ilm_expiry_replication(app, &ctx, &mut options, &source.bucket, &source.name);
    assert!(options.eval_metadata_fn.is_none());
    schedule_ilm_expiry_replication(app, &ctx, objects.clone(), &source, &expired);
    let absent = enqueue_replication_heal(app, &ctx, source.clone(), ReplicationConfig::default(), 2).await;
    assert!(absent.version_id.is_empty());

    let scheduler = Arc::new(Scheduling { storage: objects.clone(), expiry: Mutex::new(Vec::new()) });
    app.repl.scheduling.svc_set(Some(scheduler.clone()));
    with_ilm_expiry_replication(app, &ctx, &mut options, &source.bucket, &source.name);
    let (version, _, error) = options.eval_metadata_fn.unwrap()(source.clone(), None).await;
    assert_eq!(version.version_id, source.version_id);
    assert!(error.is_none());
    schedule_ilm_expiry_replication(app, &ctx, objects, &source, &expired);
    assert_eq!(*scheduler.expiry.lock(), [(String::from("january.log"), String::from("expiry-marker"))]);

    let queued = enqueue_replication_heal(app, &ctx, source, ReplicationConfig::default(), 2).await;
    assert_eq!((queued.version_id.as_str(), queued.retry_count), ("written-version", 2));
}
