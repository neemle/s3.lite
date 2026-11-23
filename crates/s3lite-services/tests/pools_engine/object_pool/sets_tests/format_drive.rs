use crate::env::*;
use s3lite_services::prelude::*;
use crate::object_pool::fixture::{PoolShape, TestServer, put_reader};
use s3lite_services::admin_types;
use s3lite_ctx::Ctx;
use std::path::PathBuf;

pub(super) fn sets_of(server: &TestServer, pool: usize) -> Arc<ErasureSets> {
    server.pools().server_pools[pool].clone()
}

fn meta_dir(server: &TestServer) -> String {
    server.app.cells.rt.sys_dirs().meta().to_string()
}

fn format_file(server: &TestServer, drive: usize) -> PathBuf {
    server.drive(0, 0, drive).join(meta_dir(server)).join("format.json")
}

fn slot(sets: &ErasureSets, set: usize, drive: usize) -> Option<Arc<dyn StorageAPI>> {
    sets.erasure_disks.read()[set][drive].clone()
}

fn empty_slot(sets: &ErasureSets, set: usize, drive: usize) {
    sets.erasure_disks.write()[set][drive] = None;
}

fn queued_for_heal(sets: &ErasureSets, endpoint: &Endpoint) -> bool {
    sets.deps.heal.background_heal_state().get_heal_local_disk_endpoints().iter().any(|queued| queued.string() == endpoint.string())
}

/// What was printed about the endpoint: the errors and how many times each was counted.
fn printed(sets: &ErasureSets, endpoint: &Endpoint) -> Option<HashMap<String, i64>> {
    sets.deps.host.options.endpoint_errors().lock().get(&endpoint.string()).cloned()
}

/// `names` of the objects that hash to the set.
pub(super) fn names_in_set(sets: &ErasureSets, set: i32, count: usize) -> Vec<String> {
    (0..10_000).map(|number| format!("object-{number}")).filter(|name| sets.get_hashed_set_index(name) == set).take(count).collect()
}

// ----------------------------------------------------------------------------- connecting the drives of a set

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_that_is_missing_from_its_slot_is_connected_again_at_its_place_in_the_set() {
    let server = TestServer::start("sets-reconnect").await;
    let sets = sets_of(&server, 0);
    let endpoint = sets.endpoints.endpoints[2].clone();
    empty_slot(&sets, 0, 2);

    sets.connect_disks(true).await;

    let disk = slot(&sets, 0, 2).expect("the drive is back in its slot");
    assert_eq!(disk.endpoint().string(), endpoint.string());
    assert_eq!(disk.get_disk_id().expect("the id of the drive"), sets.format.erasure.sets[0][2], "the drive has the id of its place in the format");
    assert!(sets.last_connect_disks_op_time.lock().is_some(), "the time of the connect run is kept");
    assert!(sets.deps.drives.contains(&endpoint.string()), "a local drive is registered");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_that_comes_back_with_an_unfinished_healing_is_queued_for_the_heal() {
    let server = TestServer::start("sets-reconnect-healing").await;
    let sets = sets_of(&server, 0);
    let endpoint = sets.endpoints.endpoints[1].clone();
    let disk = slot(&sets, 0, 1).expect("a drive");
    let mut tracker = init_healing_tracker(disk, "heal-id-reconnect", sets.sys());
    tracker.save(server.app, &Ctx::background()).await.expect("the tracker of the healing");
    empty_slot(&sets, 0, 1);

    sets.connect_disks(false).await;

    assert!(slot(&sets, 0, 1).is_some(), "the drive is in its slot again");
    assert!(queued_for_heal(&sets, &endpoint), "its healing is not finished");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_local_drive_without_a_format_is_queued_for_the_heal_and_not_reported() {
    let server = TestServer::start("sets-reconnect-unformatted").await;
    let sets = sets_of(&server, 0);
    let endpoint = sets.endpoints.endpoints[1].clone();
    std::fs::remove_file(format_file(&server, 1)).expect("the format of the drive");
    empty_slot(&sets, 0, 1);

    sets.connect_disks(true).await;

    assert!(queued_for_heal(&sets, &endpoint), "an unformatted drive is healed");
    assert!(slot(&sets, 0, 1).is_none(), "it is not put into the set before the heal");
    assert!(printed(&sets, &endpoint).is_none(), "a drive that is only unformatted is not an error to print");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_whose_format_cannot_be_read_is_reported_once_and_only_when_the_run_is_asked_to_report() {
    let server = TestServer::start("sets-reconnect-damaged").await;
    let sets = sets_of(&server, 0);
    let endpoint = sets.endpoints.endpoints[3].clone();
    std::fs::write(format_file(&server, 3), b"this is not a format").expect("a damaged format");
    empty_slot(&sets, 0, 3);

    sets.connect_disks(false).await;
    assert!(printed(&sets, &endpoint).is_none(), "a quiet run reports nothing");

    sets.connect_disks(true).await;
    let errors = printed(&sets, &endpoint).expect("the failure is reported");
    assert_eq!(errors.values().copied().collect::<Vec<_>>(), vec![1], "{errors:?}");
    sets.connect_disks(true).await;
    assert_eq!(printed(&sets, &endpoint).expect("reported").values().copied().collect::<Vec<_>>(), vec![1], "the same failure is not reported again");
    assert!(slot(&sets, 0, 3).is_none());
    assert!(!queued_for_heal(&sets, &endpoint), "a damaged format is not a drive to heal");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_is_refused_when_the_slot_of_its_place_holds_another_drive() {
    let server = TestServer::start("sets-reconnect-ordering").await;
    let sets = sets_of(&server, 0);
    let (lost, holder) = (sets.endpoints.endpoints[1].clone(), sets.endpoints.endpoints[2].clone());
    let holder_disk = slot(&sets, 0, 2);
    sets.erasure_disks.write()[0][1] = holder_disk;

    sets.connect_disks(true).await;

    assert_eq!(slot(&sets, 0, 1).expect("the slot is not emptied").endpoint().string(), holder.string(), "the drive that holds the place stays");
    let errors = printed(&sets, &lost).expect("the refusal is reported");
    assert!(errors.keys().any(|error| error.contains("unexpected drive ordering")), "{errors:?}");
}

/// Rewrites the format file of the drive so that it names `to` where it named `from`: its own place, and its place in the sets.
fn rename_drive_in_format(server: &TestServer, drive: usize, from: &str, to: &str) {
    let path = format_file(server, drive);
    let text = std::fs::read_to_string(&path).expect("the format");
    assert!(text.contains(from), "the format names the drive");
    std::fs::write(&path, text.replace(from, to)).expect("the format is written");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_that_belongs_to_another_deployment_is_refused_and_reported() {
    let server = TestServer::start("sets-reconnect-foreign").await;
    let sets = sets_of(&server, 0);
    let endpoint = sets.endpoints.endpoints[0].clone();
    rename_drive_in_format(&server, 0, &sets.format.erasure.sets[0][0], "00000000-0000-4000-8000-000000000000");
    empty_slot(&sets, 0, 0);

    sets.connect_disks(true).await;

    assert!(slot(&sets, 0, 0).is_none(), "a drive of another deployment is not used");
    let errors = printed(&sets, &endpoint).expect("the refusal is reported");
    assert!(errors.keys().any(|error| error.contains("do not match")), "{errors:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_whose_format_does_not_name_its_own_place_is_not_opened_and_is_reported_once() {
    let server = TestServer::start("sets-reconnect-nameless").await;
    let sets = sets_of(&server, 0);
    let endpoint = sets.endpoints.endpoints[0].clone();
    let own = sets.format.erasure.sets[0][0].clone();
    let path = format_file(&server, 0);
    let document: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).expect("the format")).expect("a json format");
    let nobody = "00000000-0000-4000-8000-000000000000";
    let text = serde_json::to_string(&document).expect("json").replacen(&format!("\"this\":\"{own}\""), &format!("\"this\":\"{nobody}\""), 1);
    assert!(text.contains(nobody), "the format of the drive was changed");
    std::fs::write(&path, text).expect("the format is written");
    empty_slot(&sets, 0, 0);

    sets.connect_disks(true).await;

    assert!(slot(&sets, 0, 0).is_none());
    let errors = printed(&sets, &endpoint).expect("the failure is reported");
    assert!(errors.keys().any(|error| error.contains("not found")), "{errors:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_monitor_connects_a_lost_drive_again_and_stops_when_its_context_ends() {
    let server = TestServer::start("sets-monitor").await;
    let sets = sets_of(&server, 0);
    let ctx = Ctx::background();
    let monitor = tokio::spawn(sets.clone().monitor_and_connect_endpoints(ctx.clone(), Duration::from_millis(100)));
    empty_slot(&sets, 0, 3);

    let started = std::time::Instant::now();
    while slot(&sets, 0, 3).is_none() {
        assert!(started.elapsed() < Duration::from_secs(20), "the drive was not connected again");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tokio::time::sleep(Duration::from_millis(400)).await; // some more rounds of the interval
    ctx.cancel();

    tokio::time::timeout(Duration::from_secs(5), monitor).await.expect("the monitor stops with its context").expect("no panic");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_state_of_each_drive_follows_its_format_and_the_reason_it_has_none() {
    let server = TestServer::start("sets-drive-info").await;
    let sets = sets_of(&server, 0);
    let mut own = sets.format.clone();
    own.erasure.this = sets.format.erasure.sets[0][0].clone();
    let formats = vec![Some(own), None, None, None];
    let errors: Vec<Option<Error>> = vec![None, Some(StorageError::UnformattedDisk.into()), Some(StorageError::DiskNotFound.into()), Some(anyhow!("a broken drive"))];

    let info = formats_to_drives_info(&sets.endpoints.endpoints, &formats, &errors);

    let states: Vec<&str> = info.iter().map(|drive| drive.state.as_str()).collect();
    assert_eq!(states, vec![admin_types::DRIVE_STATE_OK, admin_types::DRIVE_STATE_MISSING, admin_types::DRIVE_STATE_OFFLINE, admin_types::DRIVE_STATE_CORRUPT]);
    assert_eq!(info[0].uuid, sets.format.erasure.sets[0][0]);
    assert!(info[1..].iter().all(|drive| drive.uuid.is_empty()));
    for (index, drive) in info.iter().enumerate() {
        assert_eq!(drive.endpoint, sets.endpoints.endpoints[index].string());
    }
}

// ----------------------------------------------------------------------------- the list of deleted buckets

#[tokio::test(flavor = "multi_thread")]
async fn the_deleted_buckets_of_all_drives_are_listed_while_a_quorum_of_the_drives_answers() {
    let server = TestServer::start("sets-deleted-buckets").await;
    let sets = sets_of(&server, 0);
    let meta = meta_dir(&server);
    for (drive, bucket) in [(0, "gone-a"), (1, "gone-a"), (2, "gone-b"), (3, "gone-b")] {
        std::fs::create_dir_all(server.drive(0, 0, drive).join(&meta).join(BUCKET_META_PREFIX).join(DELETED_BUCKETS_PREFIX).join(bucket)).expect("a deleted bucket");
    }
    // an entry that cannot be looked at (a link to nowhere) is left out
    #[cfg(unix)]
    std::os::unix::fs::symlink("/nowhere/at/all", server.drive(0, 0, 0).join(&meta).join(BUCKET_META_PREFIX).join(DELETED_BUCKETS_PREFIX).join("dangling")).expect("a dangling link");
    let ctx = Ctx::background();
    let names = |found: &dashmap::DashMap<String, VolInfo>| {
        let mut names: Vec<String> = found.iter().map(|entry| entry.value().name.clone()).collect();
        names.sort();
        names
    };
    let mut disks = sets.get_disks(0)();

    let found = dashmap::DashMap::new();
    list_deleted_buckets(&ctx, &disks, &found, 2, sets.sys()).await.expect("the list");
    assert_eq!(names(&found), vec!["gone-a".to_string(), "gone-b".to_string()]);

    // a slot without a drive is left out
    disks[2] = None;
    disks[3] = None;
    let found = dashmap::DashMap::new();
    list_deleted_buckets(&ctx, &disks, &found, 2, sets.sys()).await.expect("the list of the drives that are there");
    assert_eq!(names(&found), vec!["gone-a".to_string()]);

    // a request that is canceled gets no list
    let canceled = Ctx::background();
    canceled.cancel();
    let found = dashmap::DashMap::new();
    let refused = list_deleted_buckets(&canceled, &sets.get_disks(0)(), &found, 2, sets.sys()).await.expect_err("a canceled request");
    assert!(s3lite_ctx::is_canceled(&refused), "{refused:#}");
}
