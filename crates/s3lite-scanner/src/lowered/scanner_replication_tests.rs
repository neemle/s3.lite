use super::*;
use crate::cmd::{ObjectLayer, ObjectOptions, ReplicateObjectInfo, ReplicationConfig, ReplicationScheduling};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const ARCHIVE: &str = "arn:s3lite:replication::11111111-1111-4111-8111-111111111111:archive";

#[derive(Default)]
struct Scheduling(Mutex<Vec<String>>);

#[async_trait::async_trait]
impl ReplicationScheduling for Scheduling {
    async fn enqueue_replication_heal(&self, _: &Ctx, object: ObjectInfo, config: ReplicationConfig, retry: i32)
        -> ReplicateObjectInfo {
        self.0.lock().unwrap().push(object.version_id.clone());
        assert_eq!(retry, 0);
        assert!(config.config.unwrap().has_active_rules("photos/doc", true));
        ReplicateObjectInfo {
            target_statuses: HashMap::from([(ARCHIVE.into(), object.target_replication_status(ARCHIVE))]),
            ..Default::default()
        }
    }

    fn with_ilm_expiry_replication(&self, _: &Ctx, _: &mut ObjectOptions, _: &str, _: &str) { unreachable!() }
    fn schedule_ilm_expiry_replication(&self, _: &Ctx, _: Arc<dyn ObjectLayer>, _: &ObjectInfo, _: &ObjectInfo) {
        unreachable!()
    }
}

#[tokio::test]
async fn discovered_versions_count_storage_per_replication_target_and_keep_existing_totals() {
    let app = Box::leak(Box::new(AppState::new()));
    let schedule = Arc::new(Scheduling::default());
    *app.repl.scheduling.write() = Some(schedule.clone());
    let xml = format!("<ReplicationConfiguration><Role>{ARCHIVE}</Role><Rule><ID>archive</ID>\
        <Status>Enabled</Status><Priority>1</Priority><Filter><Prefix>photos/</Prefix></Filter>\
        <Destination><Bucket>{ARCHIVE}</Bucket></Destination></Rule></ReplicationConfiguration>");
    let config = replication::parse_config(&mut xml.as_bytes()).unwrap();
    let item = ScannerItem {
        replication: ReplicationConfig { config: Some(config), remotes: None }, ..Default::default()
    };
    let mut summary = SizeSummary::default();
    let ctx = Ctx::background();
    for (size, status) in [(17, "PENDING"), (25, "FAILED"), (31, "COMPLETED")] {
        let object = ObjectInfo {
            version_id: uuid::Uuid::new_v4().to_string(), size,
            replication_status_internal: format!("{ARCHIVE}={status};"), ..Default::default()
        };
        item.heal_replication(app, &ctx, object, &mut summary).await;
    }
    assert_eq!(schedule.0.lock().unwrap().len(), 3);
    let target = &summary.repl_target_stats[ARCHIVE];
    assert_eq!((target.pending_size, target.failed_size, target.replicated_size), (17, 25, 31));
    assert_eq!(
        (summary.pending_count, summary.failed_count, summary.replicated_count, summary.replica_count), (1, 1, 1, 0)
    );
}
