use s3lite_admin_types as admin_types;
use s3lite_ilm::IlmSlots;
use std::sync::Arc;
use crate::cmd::{AppState, CachedFolder, FolderScanner, GetSizeFn, ScannerItem, ScannerService, apply_transition_rule, count_replication_status, new_transition_state};
use s3lite_types::reloc::ilm::LC_EVENT_SRC_SCANNER;
use s3lite_types::cmd::{ObjectInfo, StorageError};
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageCacheInfo, DataUsageEntry, ReplTargetSizeSummary, ReplicationConfig, SizeSummary};
use anyhow::{Result, anyhow};
use s3lite_bucket_rules::internal::bucket::{lifecycle, replication};
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use crate::data_scanner::gaps_tests::constants::{NAMESPACE, TEST_NOW};
use crate::data_scanner::gaps_tests::tree::Tree;
use crate::data_scanner::gaps_tests::visited::Visited;

pub(super) fn leaked_app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

fn days_ago(days: i64) -> Timestamp {
    Timestamp(TEST_NOW.0 - chrono::Duration::days(days))
}

fn lifecycle_of(rules: &str) -> lifecycle::Lifecycle {
    let document = format!("<LifecycleConfiguration xmlns=\"{NAMESPACE}\">{rules}</LifecycleConfiguration>");
    lifecycle::parse_lifecycle_config(document.as_bytes()).expect("a lifecycle configuration")
}

fn rule(actions: &str) -> lifecycle::Lifecycle {
    lifecycle_of(&format!("<Rule><ID>r</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter>{actions}</Rule>"))
}

fn retention(enabled: bool) -> lock::Retention {
    lock::Retention { lock_enabled: enabled, ..Default::default() }
}

fn replication_config() -> replication::Config {
    let document = format!(
        "<ReplicationConfiguration xmlns=\"{NAMESPACE}\"><Role>arn:s3lite:replication::11111111-1111-4111-8111-111111111111:target</Role><Rule><ID>all</ID><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication><DeleteReplication><Status>Enabled</Status></DeleteReplication><Filter><Prefix></Prefix></Filter><Destination><Bucket>arn:s3lite:replication::11111111-1111-4111-8111-111111111111:target</Bucket></Destination></Rule></ReplicationConfiguration>"
    );
    replication::parse_config(&mut document.as_bytes()).expect("a replication configuration")
}

/// A noncurrent version that went noncurrent 15 days ago.
fn noncurrent_version() -> ObjectInfo {
    ObjectInfo { name: "doc".into(), version_id: "11111111-1111-4111-8111-111111111111".into(), mod_time: days_ago(20), successor_mod_time: days_ago(15), is_latest: false, ..Default::default() }
}

fn latest_version() -> ObjectInfo {
    ObjectInfo { name: "doc".into(), version_id: "22222222-2222-4222-8222-222222222222".into(), mod_time: days_ago(20), is_latest: true, ..Default::default() }
}

async fn action_for(lifecycle: &lifecycle::Lifecycle, retention: lock::Retention, replication: Option<&replication::Config>, object: ObjectInfo) -> lifecycle::Action {
    s3lite_ilm::eval_action_from_lifecycle_at(&Ctx::background(), lifecycle.clone(), retention, replication, object, *TEST_NOW).await.action
}

#[tokio::test]
async fn no_action_is_taken_for_an_object_no_rule_is_due_for() {
    let lifecycle = rule("<Expiration><Days>30</Days></Expiration>");
    assert_eq!(action_for(&lifecycle, retention(false), None, latest_version()).await, lifecycle::NONE_ACTION);
}

#[tokio::test]
async fn the_expiry_of_an_object_is_chosen_whatever_the_lock_says_it_is_decided_again_when_it_is_applied() {
    let lifecycle = rule("<Expiration><Days>1</Days></Expiration>");
    let mut held = latest_version();
    held.user_defined.insert("x-amz-object-lock-legal-hold".into(), "ON".into());
    assert_eq!(action_for(&lifecycle, retention(true), None, held).await, lifecycle::DELETE_ACTION);
    assert_eq!(action_for(&lifecycle, retention(false), None, latest_version()).await, lifecycle::DELETE_ACTION);
}

#[tokio::test]
async fn the_expiry_of_all_versions_waits_in_a_bucket_with_object_lock() {
    let lifecycle = rule("<Expiration><Days>1</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration>");
    assert_eq!(action_for(&lifecycle, retention(false), None, latest_version()).await, lifecycle::DELETE_ALL_VERSIONS_ACTION);
    assert_eq!(action_for(&lifecycle, retention(true), None, latest_version()).await, lifecycle::NONE_ACTION, "a version below could be under retention");
}

#[tokio::test]
async fn an_expired_delete_marker_takes_all_versions_unless_the_bucket_has_object_lock() {
    let lifecycle = rule("<DelMarkerExpiration><Days>1</Days></DelMarkerExpiration>");
    let marker = ObjectInfo { delete_marker: true, ..latest_version() };
    assert_eq!(action_for(&lifecycle, retention(false), None, marker.clone()).await, lifecycle::DEL_MARKER_DELETE_ALL_VERSIONS_ACTION);
    assert_eq!(action_for(&lifecycle, retention(true), None, marker).await, lifecycle::NONE_ACTION);
}

#[tokio::test]
async fn the_expiry_of_a_noncurrent_version_waits_for_what_protects_it() {
    let lifecycle = rule("<NoncurrentVersionExpiration><NoncurrentDays>1</NoncurrentDays></NoncurrentVersionExpiration>");
    let pending_purge = ObjectInfo { version_purge_status: replication::VERSION_PURGE_PENDING.clone(), ..noncurrent_version() };
    let mut held = noncurrent_version();
    held.user_defined.insert("x-amz-object-lock-legal-hold".into(), "ON".into());
    let replicated = replication_config();

    assert_eq!(action_for(&lifecycle, retention(false), None, noncurrent_version()).await, lifecycle::DELETE_VERSION_ACTION);
    // a version without an ID is never expired
    let anonymous = ObjectInfo { version_id: String::new(), ..noncurrent_version() };
    assert_eq!(action_for(&lifecycle, retention(false), None, anonymous).await, lifecycle::NONE_ACTION);
    // legal hold, and only where the bucket has object lock
    assert_eq!(action_for(&lifecycle, retention(true), None, held.clone()).await, lifecycle::NONE_ACTION);
    assert_eq!(action_for(&lifecycle, retention(false), None, held).await, lifecycle::DELETE_VERSION_ACTION);
    assert_eq!(action_for(&lifecycle, retention(true), None, noncurrent_version()).await, lifecycle::DELETE_VERSION_ACTION, "no hold, no retention");
    // a purge that the replication has not done yet, and only where a rule replicates the object
    assert_eq!(action_for(&lifecycle, retention(false), Some(&replicated), pending_purge.clone()).await, lifecycle::NONE_ACTION);
    assert_eq!(action_for(&lifecycle, retention(false), None, pending_purge).await, lifecycle::DELETE_VERSION_ACTION);
    assert_eq!(action_for(&lifecycle, retention(false), Some(&replicated), noncurrent_version()).await, lifecycle::DELETE_VERSION_ACTION, "nothing to purge");
}

#[test]
fn a_transition_is_queued_for_an_object_with_data_and_for_nothing_else() {
    let app = leaked_app();
    let event = lifecycle::Event { action: lifecycle::TRANSITION_ACTION, storage_class: "WARM".into(), ..Default::default() };
    let object = ObjectInfo { name: "doc".into(), ..Default::default() };
    // no transition workers: the object is accepted and nothing runs it
    assert!(apply_transition_rule(&app.ilm, event.clone(), LC_EVENT_SRC_SCANNER, object.clone()));

    let state = new_transition_state(Ctx::background(), app);
    app.ilm.set_transition_state(state.clone());
    assert!(apply_transition_rule(&app.ilm, event.clone(), LC_EVENT_SRC_SCANNER, object));
    assert!(!apply_transition_rule(&app.ilm, event.clone(), LC_EVENT_SRC_SCANNER, ObjectInfo { delete_marker: true, ..Default::default() }));
    assert!(!apply_transition_rule(&app.ilm, event, LC_EVENT_SRC_SCANNER, ObjectInfo { is_dir: true, ..Default::default() }));
    let mut receiver = state.transition_ch_rx.try_lock().unwrap();
    let task = receiver.try_recv().expect("the object is queued");
    assert_eq!((task.obj_info.name.as_str(), task.event.storage_class.as_str(), task.src), ("doc", "WARM", LC_EVENT_SRC_SCANNER));
    assert!(receiver.try_recv().is_err(), "a delete marker and a directory are not queued");
}

// ----------------------------------------------------------------------------- the replication of a scanned object

fn pending_size_summary() -> (ReplTargetSizeSummary, SizeSummary) {
    (ReplTargetSizeSummary::default(), SizeSummary::default())
}

#[test]
fn an_object_is_counted_in_the_replication_status_of_its_target() {
    let (mut target, mut total) = pending_size_summary();
    count_replication_status(&replication::PENDING, 10, &mut target, &mut total);
    count_replication_status(&replication::FAILED, 20, &mut target, &mut total);
    count_replication_status(&replication::COMPLETED, 40, &mut target, &mut total);
    count_replication_status(&replication::COMPLETED_LEGACY, 80, &mut target, &mut total);
    // a replica, and an object without a status, are in no count
    count_replication_status(&replication::REPLICA, 160, &mut target, &mut total);
    count_replication_status(&replication::StatusType(String::new()), 320, &mut target, &mut total);

    assert_eq!((target.pending_count, target.pending_size), (1, 10));
    assert_eq!((target.failed_count, target.failed_size), (1, 20));
    assert_eq!((target.replicated_count, target.replicated_size), (2, 120));
    assert_eq!((total.pending_count, total.pending_size, total.failed_count, total.failed_size, total.replicated_count, total.replicated_size), (1, 10, 1, 20, 2, 120));
}

fn replicated_item() -> ScannerItem {
    ScannerItem { replication: ReplicationConfig { config: Some(replication_config()), remotes: None }, ..Default::default() }
}

#[tokio::test]
async fn a_replica_is_counted_and_a_version_without_replication_work_is_not() {
    let app = leaked_app();
    let ctx = Ctx::background();
    let replica = ObjectInfo { name: "doc".into(), version_id: "v1".into(), size: 7, mod_time: days_ago(1), replication_status: replication::REPLICA.clone(), ..Default::default() };

    let mut summary = SizeSummary::default();
    replicated_item().heal_replication(app, &ctx, replica.clone(), &mut summary).await;
    assert_eq!((summary.replica_count, summary.replica_size), (1, 7));
    assert!(summary.repl_target_stats.is_empty(), "no target is known to the scanner");

    // no version ID, or no configuration: nothing is looked at
    let mut summary = SizeSummary::default();
    replicated_item().heal_replication(app, &ctx, ObjectInfo { version_id: String::new(), ..replica.clone() }, &mut summary).await;
    ScannerItem::default().heal_replication(app, &ctx, replica.clone(), &mut summary).await;
    // a delete marker and a purge are not counted as objects
    replicated_item().heal_replication(app, &ctx, ObjectInfo { delete_marker: true, ..replica.clone() }, &mut summary).await;
    replicated_item().heal_replication(app, &ctx, ObjectInfo { version_purge_status: replication::VERSION_PURGE_PENDING.clone(), ..replica }, &mut summary).await;
    assert_eq!((summary.replica_count, summary.replica_size), (0, 0));
}

#[test]
fn the_name_of_a_scanned_object_is_the_last_element_of_the_directory_of_its_metadata() {
    let mut item = ScannerItem { prefix: "photos/2024/cat.png".into(), object_name: "xl.meta".into(), ..Default::default() };
    item.transform_meta_dir();
    assert_eq!((item.prefix.as_str(), item.object_name.as_str()), ("photos/2024", "cat.png"));
    assert_eq!(item.object_path(), "photos/2024/cat.png");

    let mut top = ScannerItem { prefix: "cat.png".into(), object_name: "xl.meta".into(), ..Default::default() };
    top.transform_meta_dir();
    assert_eq!((top.prefix.as_str(), top.object_name.as_str()), ("", "cat.png"));
    assert_eq!(top.object_path(), "cat.png");
}

/// The size of the file of an item; the name decides on the failures: `skip`, `ignore` and `boom` fail.
pub(super) fn sized_by_file(visited: &Visited) -> GetSizeFn {
    let visited = visited.clone();
    Arc::new(move |item: ScannerItem| -> Result<SizeSummary> {
        visited.lock().push(item.path.clone());
        match item.object_name.as_str() {
            "skip" => Err(StorageError::SkipFile.into()),
            "ignore" => Err(StorageError::IgnoreFileContrib.into()),
            "boom" => Err(anyhow!("the size cannot be read")),
            _ => Ok(SizeSummary { total_size: std::fs::metadata(&item.path).unwrap().len() as i64, ..Default::default() }),
        }
    })
}

pub(super) fn folder_scanner(app: &'static AppState, tree: &Tree, get_size: GetSizeFn, old_cache: DataUsageCache) -> FolderScanner {
    let info = DataUsageCacheInfo { name: "bucket".to_string(), next_cycle: old_cache.info.next_cycle, ..Default::default() };
    FolderScanner {
        svc: ScannerService::of(app),
        root: tree.root().to_string(),
        get_size,
        old_cache,
        new_cache: DataUsageCache { info: info.clone(), ..Default::default() },
        update_cache: DataUsageCache { info, ..Default::default() },
        data_usage_scanner_debug: false,
        heal_object_select: 0,
        scan_mode: admin_types::HEAL_NORMAL_SCAN,
        we_sleep: Arc::new(|| false),
        should_heal: Arc::new(|| false),
        disks: Vec::new(),
        disks_quorum: 0,
        updates: None,
        last_update: Timestamp::default(),
        update_current_path: Arc::new(|_| {}),
    }
}

pub(super) async fn scan_bucket(scanner: &mut FolderScanner, ctx: &Ctx) -> (Result<()>, DataUsageEntry) {
    let mut into = DataUsageEntry::default();
    let folder = CachedFolder { name: "bucket".to_string(), parent: None, object_heal_prob_div: 1 };
    let outcome = scanner.scan_folder(ctx, folder, &mut into).await;
    (outcome, into)
}

pub(super) fn totals(scanner: &FolderScanner) -> (u64, i64) {
    let flat = scanner.new_cache.size_recursive("bucket").expect("the bucket is in the cache");
    (flat.objects, flat.size)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_scan_sizes_the_files_of_the_tree_and_reports_the_folders_it_enters() {
    let tree = Tree::new("sizes");
    tree.file("a", 10);
    tree.file("sub/b", 20);
    tree.file("sub/c", 30);
    let visited = Visited::default();
    let mut scanner = folder_scanner(leaked_app(), &tree, sized_by_file(&visited), DataUsageCache::default());
    let entered: Arc<parking_lot::Mutex<Vec<String>>> = Arc::default();
    let sink = entered.clone();
    scanner.update_current_path = Arc::new(move |path: &str| sink.lock().push(path.to_string()));

    let (outcome, root) = scan_bucket(&mut scanner, &Ctx::background()).await;

    outcome.expect("the scan");
    assert_eq!((root.objects, root.size), (1, 10), "the files of the folder itself");
    assert_eq!(totals(&scanner), (3, 60), "and below it");
    assert_eq!(visited.lock().len(), 3);
    assert_eq!(*entered.lock(), ["bucket/sub"]);
    assert!(scanner.new_cache.find("bucket/sub").unwrap().compacted, "a folder with few objects is kept as one total");
}
