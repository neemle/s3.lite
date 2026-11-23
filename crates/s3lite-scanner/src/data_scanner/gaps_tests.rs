//! The folder scanner over a directory tree (no object layer under it), the lifecycle action chosen for a version of an
//! object, and the counts of the replication status of a scanned object.
use s3lite_ilm::IlmSlots;
use super::*;
use std::sync::Arc;
use crate::cmd::CachedFolder;
use crate::cmd::DATA_SCANNER_COMPACT_LEAST_OBJECT;
use crate::cmd::DATA_USAGE_UPDATE_DIR_CYCLES;
use crate::cmd::FolderScanner;
use crate::cmd::GetSizeFn;
use s3lite_types::reloc::ilm::LC_EVENT_SRC_SCANNER;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::usage_cache::ReplTargetSizeSummary;
use s3lite_types::reloc::usage_cache::ReplicationConfig;
use anyhow::Result;
use crate::cmd::ScannerItem;
use crate::cmd::ScannerMetric::ScannerMetricYield;
use crate::cmd::ScannerService;
use s3lite_types::reloc::usage_cache::SizeSummary;
use s3lite_types::cmd::StorageError;
use anyhow::anyhow;
use crate::cmd::apply_transition_rule;
use crate::cmd::count_replication_status;
use crate::cmd::eval_action_from_lifecycle;
use s3lite_types::reloc::usage_cache::hash_path;
use crate::cmd::new_transition_state;
use s3lite_admin_types as admin_types;
use crate::cmd::AppState;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_bucket_rules::internal::bucket::replication;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageCacheInfo, DataUsageEntry};
use std::path::PathBuf;

fn leaked_app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

/// The instant the test objects are aged from: one fixed value, so that no clock read decides a rule that fires at a day edge.
static TEST_NOW: std::sync::LazyLock<Timestamp> = std::sync::LazyLock::new(|| Timestamp(chrono::Utc::now()));

fn days_ago(days: i64) -> Timestamp {
    Timestamp(TEST_NOW.0 - chrono::Duration::days(days))
}

// ----------------------------------------------------------------------------- the lifecycle action of a version

const NAMESPACE: &str = "http://s3.amazonaws.com/doc/2006-03-01/";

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
        "<ReplicationConfiguration xmlns=\"{NAMESPACE}\"><Role>arn:minio:replication::11111111-1111-4111-8111-111111111111:target</Role><Rule><ID>all</ID><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication><DeleteReplication><Status>Enabled</Status></DeleteReplication><Filter><Prefix></Prefix></Filter><Destination><Bucket>arn:minio:replication::11111111-1111-4111-8111-111111111111:target</Bucket></Destination></Rule></ReplicationConfiguration>"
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

// ----------------------------------------------------------------------------- the folder scanner

/// A directory tree in the temporary directory, removed with the value.
struct Tree(PathBuf);

impl Tree {
    fn new(tag: &str) -> Tree {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
        let root = std::env::temp_dir().join(format!("s3lite-folder-scan-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(root.join("bucket")).unwrap();
        Tree(root)
    }

    fn file(&self, relative: &str, size: usize) {
        let path = self.0.join("bucket").join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![b'x'; size]).unwrap();
    }

    fn root(&self) -> &str {
        self.0.to_str().unwrap()
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

type Visited = Arc<parking_lot::Mutex<Vec<String>>>;

/// The size of the file of an item; the name decides on the failures: `skip`, `ignore` and `boom` fail.
fn sized_by_file(visited: &Visited) -> GetSizeFn {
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

fn folder_scanner(app: &'static AppState, tree: &Tree, get_size: GetSizeFn, old_cache: DataUsageCache) -> FolderScanner {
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

async fn scan_bucket(scanner: &mut FolderScanner, ctx: &Ctx) -> (Result<()>, DataUsageEntry) {
    let mut into = DataUsageEntry::default();
    let folder = CachedFolder { name: "bucket".to_string(), parent: None, object_heal_prob_div: 1 };
    let outcome = scanner.scan_folder(ctx, folder, &mut into).await;
    (outcome, into)
}

fn totals(scanner: &FolderScanner) -> (u64, i64) {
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_the_size_of_which_fails_is_left_out_and_one_that_is_ignored_is_not_counted() {
    let tree = Tree::new("failures");
    for name in ["ok", "skip", "ignore", "boom"] {
        tree.file(name, 5);
    }
    let visited = Visited::default();
    let mut scanner = folder_scanner(leaked_app(), &tree, sized_by_file(&visited), DataUsageCache::default());
    scanner.data_usage_scanner_debug = true;

    let (outcome, root) = scan_bucket(&mut scanner, &Ctx::background()).await;

    outcome.expect("the scan goes on");
    assert_eq!(visited.lock().len(), 4, "every file is asked for");
    assert_eq!((root.objects, root.size), (1, 5), "only the file that was sized is an object");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_scan_of_a_context_that_ended_does_nothing_and_one_that_ends_stops_at_the_next_entry() {
    let tree = Tree::new("cancelled");
    for name in ["one", "two", "three"] {
        tree.file(name, 1);
    }
    let visited = Visited::default();
    let ended = Ctx::background().child();
    ended.cancel();
    let mut scanner = folder_scanner(leaked_app(), &tree, sized_by_file(&visited), DataUsageCache::default());
    let (outcome, _) = scan_bucket(&mut scanner, &ended).await;
    assert_eq!(outcome.expect_err("nothing is scanned").to_string(), "context canceled");
    assert!(visited.lock().is_empty());

    // the first file ends the scan: the next entry is not looked at
    let ctx = Ctx::background().child();
    let canceller = ctx.clone();
    let seen = visited.clone();
    let get_size: GetSizeFn = Arc::new(move |item: ScannerItem| {
        seen.lock().push(item.path.clone());
        canceller.cancel();
        Ok(SizeSummary { total_size: 1, ..Default::default() })
    });
    let mut scanner = folder_scanner(leaked_app(), &tree, get_size, DataUsageCache::default());
    let (outcome, root) = scan_bucket(&mut scanner, &ctx).await;
    outcome.expect("a scan that is ended is not an error of the folder");
    assert_eq!(visited.lock().len(), 1);
    assert_eq!(root.objects, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_with_many_objects_stays_a_branch_unless_it_holds_only_objects() {
    let tree = Tree::new("compaction");
    for index in 0..DATA_SCANNER_COMPACT_LEAST_OBJECT + 100 {
        tree.file(&format!("flat/f{index}"), 1);
    }
    for index in 0..DATA_SCANNER_COMPACT_LEAST_OBJECT {
        tree.file(&format!("big/f{index}"), 1);
    }
    tree.file("big/inner/g0", 1);
    tree.file("big/inner/g1", 1);
    let visited = Visited::default();
    let mut scanner = folder_scanner(leaked_app(), &tree, sized_by_file(&visited), DataUsageCache::default());

    let (outcome, _) = scan_bucket(&mut scanner, &Ctx::background()).await;

    outcome.expect("the scan");
    assert!(scanner.new_cache.find("bucket/flat").unwrap().compacted, "only objects below: one total");
    let big = scanner.new_cache.find("bucket/big").unwrap();
    assert!(!big.compacted, "objects and a branch with more than an object in it");
    assert!(big.children.contains("bucket/big/inner"));
    assert_eq!(totals(&scanner).0, (DATA_SCANNER_COMPACT_LEAST_OBJECT * 2 + 102) as u64);
}

/// The cycle at which the folder is (or is not) among those the scan visits again.
fn cycle_visiting(folder: &str, visited: bool) -> u32 {
    (0..DATA_USAGE_UPDATE_DIR_CYCLES as u32).find(|cycle| hash_path(folder).mod_(*cycle, DATA_USAGE_UPDATE_DIR_CYCLES as u32) == visited).expect("a cycle")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_compacted_folder_is_scanned_again_only_in_its_cycle_and_a_folder_that_vanished_is_dropped() {
    let tree = Tree::new("cycles");
    tree.file("a/x", 1);
    tree.file("b/y", 2);
    let visited = Visited::default();
    let mut first = folder_scanner(leaked_app(), &tree, sized_by_file(&visited), DataUsageCache::default());
    scan_bucket(&mut first, &Ctx::background()).await.0.expect("the first scan");
    assert_eq!(totals(&first), (2, 3));
    visited.lock().clear();

    // not the cycle of a: its totals are taken over from the cache, its files are not read again
    let mut old = first.new_cache.clone();
    old.info.next_cycle = cycle_visiting("bucket/a", false);
    let mut second = folder_scanner(leaked_app(), &tree, sized_by_file(&visited), old);
    scan_bucket(&mut second, &Ctx::background()).await.0.expect("the second scan");
    assert!(!visited.lock().iter().any(|path| path.contains("/a/")), "{:?}", visited.lock());
    assert_eq!(totals(&second), (2, 3), "the totals are the same");

    // the cycle of a: it is read again, and a folder that is gone from the drive is checked for healing
    std::fs::remove_dir_all(tree.0.join("bucket/b")).unwrap();
    visited.lock().clear();
    let mut old = first.new_cache.clone();
    old.info.next_cycle = cycle_visiting("bucket/a", true);
    let mut third = folder_scanner(leaked_app(), &tree, sized_by_file(&visited), old);
    third.should_heal = Arc::new(|| true);
    scan_bucket(&mut third, &Ctx::background()).await.0.expect("the third scan");
    assert!(visited.lock().iter().any(|path| path.ends_with("/a/x")));
    assert_eq!(totals(&third), (1, 1), "the folder that vanished is not in the new cache: no drive to check it on");

    // the same where the scan does not heal at all
    let mut old = first.new_cache.clone();
    old.info.next_cycle = cycle_visiting("bucket/a", true);
    let mut fourth = folder_scanner(leaked_app(), &tree, sized_by_file(&visited), old);
    scan_bucket(&mut fourth, &Ctx::background()).await.0.expect("the fourth scan");
    assert_eq!(totals(&fourth), (1, 1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_scan_that_sleeps_yields_between_the_folders_and_sends_its_totals_to_the_updates() {
    let tree = Tree::new("updates");
    tree.file("a/x", 1);
    tree.file("b/y", 2);
    let app = leaked_app();
    let visited = Visited::default();
    let mut scanner = folder_scanner(app, &tree, sized_by_file(&visited), DataUsageCache::default());
    scanner.we_sleep = Arc::new(|| true);
    let (sender, mut receiver) = tokio::sync::mpsc::channel::<DataUsageEntry>(8);
    scanner.updates = Some(sender);

    scan_bucket(&mut scanner, &Ctx::background()).await.0.expect("the scan");

    let update = receiver.try_recv().expect("the totals so far");
    assert!(update.objects >= 1);
    assert!(receiver.try_recv().is_err(), "at most one update a minute");
    assert!(app.scanner.scanner_metrics.operations[ScannerMetricYield as usize].load(std::sync::atomic::Ordering::SeqCst) >= 1, "the scan yielded");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_directory_that_is_not_a_valid_bucket_is_not_read() {
    let tree = Tree::new("invalid");
    // a name of two letters is no bucket name
    let directory = tree.0.join("ab");
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("x"), b"x").unwrap();
    let visited = Visited::default();
    let mut scanner = folder_scanner(leaked_app(), &tree, sized_by_file(&visited), DataUsageCache::default());
    scanner.data_usage_scanner_debug = true;
    let mut into = DataUsageEntry::default();
    let folder = CachedFolder { name: "ab".to_string(), parent: None, object_heal_prob_div: 1 };

    scanner.scan_folder(&Ctx::background(), folder, &mut into).await.expect("the listing stops, the scan does not fail");

    assert!(visited.lock().is_empty());
    assert_eq!(into.objects, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_with_very_many_subfolders_is_kept_as_one_total_and_scanned_into_itself() {
    let tree = Tree::new("many-folders");
    for index in 0..DATA_SCANNER_COMPACT_AT_FOLDERS {
        std::fs::create_dir_all(tree.0.join(format!("bucket/many/d{index}"))).unwrap();
    }
    tree.file("many/d0/f", 3);
    let visited = Visited::default();
    let mut scanner = folder_scanner(leaked_app(), &tree, sized_by_file(&visited), DataUsageCache::default());

    let (outcome, _) = scan_bucket(&mut scanner, &Ctx::background()).await;

    outcome.expect("the scan");
    let many = scanner.new_cache.find("bucket/many").expect("the folder is in the cache");
    assert!(many.compacted, "the subfolders are not tracked one by one");
    assert!(many.children.is_empty());
    assert_eq!((many.objects, many.size), (1, 3), "what is below them is in its total");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_scan_that_ends_in_the_first_subfolder_leaves_the_others_unread() {
    let tree = Tree::new("cancel-subfolders");
    tree.file("a/x", 1);
    tree.file("b/y", 1);
    let visited = Visited::default();
    let ctx = Ctx::background().child();
    let canceller = ctx.clone();
    let seen = visited.clone();
    let get_size: GetSizeFn = Arc::new(move |item: ScannerItem| {
        seen.lock().push(item.path.clone());
        canceller.cancel();
        Ok(SizeSummary { total_size: 1, ..Default::default() })
    });
    let mut scanner = folder_scanner(leaked_app(), &tree, get_size, DataUsageCache::default());

    let (outcome, _) = scan_bucket(&mut scanner, &ctx).await;

    outcome.expect("an ended scan is not an error of the folder");
    assert_eq!(visited.lock().len(), 1, "{:?}", visited.lock());
}
