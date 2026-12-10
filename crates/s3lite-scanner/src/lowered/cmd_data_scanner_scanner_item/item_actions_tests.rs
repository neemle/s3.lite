use super::*;
use crate::cmd::{AppState, new_expiry_state, new_transition_state};
use crate::scanner_buckets_tests::ScannerBuckets;
use crate::scanner_events_tests::ScannerEvents;
use crate::scanner_objects_tests::ScannerObjects;
use s3lite_time::Timestamp;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;

#[path = "item_actions_tests/version_expiry_accounting.rs"]
mod version_expiry_accounting;

fn versions(latest: ObjectInfo, older: ObjectInfo, unversioned: bool) -> VersionEvents {
    let versions = vec![latest, older];
    VersionEvents {
        options: versions.iter().map(ObjectInfo::to_lifecycle_opts).collect(),
        versions, unversioned, to_delete: Vec::new(), noncurrent_events: Vec::new(),
        cumulative_size: 0, remaining_versions: 2,
    }
}

fn object(size: i64) -> ObjectInfo {
    ObjectInfo {
        bucket: "bucket".into(), name: "doc".into(), size,
        version_id: uuid::Uuid::new_v4().to_string(),
        is_latest: true,
        num_versions: 1,
        mod_time: Timestamp(Timestamp::now().0 - chrono::Duration::days(10)),
        ..Default::default()
    }
}

fn damaged_object() -> ObjectInfo {
    let mut damaged = object(41);
    damaged.user_defined.insert(format!("{RESERVED_METADATA_PREFIX}compression"), "s2".into());
    damaged.user_defined.insert(format!("{RESERVED_METADATA_PREFIX}actual-size"), "bad".into());
    damaged
}

fn item() -> ScannerItem {
    ScannerItem { bucket: "bucket".into(), prefix: "photos".into(), object_name: "doc".into(), ..Default::default() }
}

fn actions<'a>(item: &'a ScannerItem, ctx: &'a Ctx, store: Arc<ScannerObjects>, summary: &'a mut SizeSummary)
    -> ItemActions<'a> {
    let app = Box::leak(Box::new(AppState::new()));
    ScannerBuckets::install(app, false, false);
    ItemActions {
        item, svc: ScannerService::of(app), ctx, obj_api: store, versions: Vec::new(),
        retention: lock::Retention::default(), summary,
        accounting: Arc::new(|_, size, _, summary| summary.total_size += size),
    }
}

fn expiry_queue(scan: &ItemActions<'_>) -> tokio::sync::mpsc::Receiver<s3lite_ilm::ExpiryOpMsg> {
    let expiry = new_expiry_state(scan.ctx.clone(), scan.obj_api.clone(), 0, scan.svc.app);
    let (send, receive) = tokio::sync::mpsc::channel(8);
    *expiry.workers.write() = Some(Arc::new(vec![send]));
    scan.svc.app.ilm.set_expiry_state(expiry);
    receive
}
