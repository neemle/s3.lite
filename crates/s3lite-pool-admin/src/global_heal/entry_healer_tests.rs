use super::*;
use crate::global_heal::BucketRules;
use crate::pool_admin_test_support::offline_pools;
use s3lite_heal::new_bg_heal_sequence;
use s3lite_ports::cmd::HealingTracker;
use std::collections::VecDeque;
use tokio::sync::mpsc;

type HealReply = Result<admin_types::HealResultItem>;
const HEALTHY: &str = "f66028de-c75b-46d4-982a-ecb42c9664c1";
const OFFLINE: &str = "ced5766d-d64a-45ae-9411-478aae6c1eb5";
const GONE: &str = "492f7666-1d46-4b39-b986-946e3298a751";
const GONE_KEY: &str = "949d439a-a3de-4eb6-bf7a-0c103c93eb88";
const UNREADABLE: &str = "543acdc1-a291-482f-aa4c-885d71cc0e32";
const NEWER: &str = "47184c16-4d43-4a07-8acc-b89a7a76f018";

fn scripted_healer(
    ctx: &Ctx,
    started: Timestamp,
    replies: Vec<(&'static str, HealReply)>,
) -> (EntryHealer, mpsc::Receiver<HealEntryResult>) {
    let pools = offline_pools(1);
    let deps = pools.deps.clone();
    let sequence = new_bg_heal_sequence(deps.app);
    let (results, receiver) = mpsc::channel(1);
    let heal_in_pool: HealInPool = {
        let replies = Arc::new(parking_lot::Mutex::new(VecDeque::from(replies)));
        Arc::new(move |_, bucket, object, version, options| {
            assert_eq!(bucket, "photos");
            assert_eq!(object, "image.jpg");
            assert_eq!(options.scan_mode, admin_types::HEAL_NORMAL_SCAN);
            let (expected, reply) = replies.lock().pop_front().expect("unexpected heal call");
            assert_eq!(version, expected);
            Box::pin(async move { reply })
        })
    };
    let tracker = Arc::new(SharedHealingTracker::new(
        HealingTracker {
            disk_index: 0,
            started,
            ..Default::default()
        },
        deps.app,
    ));
    let scheduler = LifecycleScheduler {
        deps: deps.clone(),
        ctx: ctx.clone(),
        object_layer: pools,
        rules: Arc::new(BucketRules {
            versioning: None,
            lifecycle: None,
            retention: Default::default(),
            replication: None,
        }),
    };
    let sink = ResultSink {
        ctx: ctx.clone(),
        results,
        sequence: sequence.clone(),
    };
    let workers = Arc::new(workers::new(1).unwrap());
    (
        EntryHealer {
            deps,
            ctx: ctx.clone(),
            tracker,
            sink,
            sequence,
            heal_in_pool,
            scheduler,
            workers,
            started,
        },
        receiver,
    )
}

fn stored_version(id: &str, mod_time: Timestamp) -> FileInfo {
    FileInfo {
        name: "image.jpg".into(),
        version_id: id.into(),
        size: 256,
        mod_time,
        ..Default::default()
    }
}

fn drive_result(state: &str) -> admin_types::HealResultItem {
    let mut result = admin_types::HealResultItem {
        object_size: 256,
        ..Default::default()
    };
    result.after.drives.push(admin_types::HealDriveInfo {
        state: state.into(),
        ..Default::default()
    });
    result
}

#[tokio::test]
async fn a_heal_reports_healthy_and_unexpected_drive_states_and_ignores_missing_versions() {
    let ctx = Ctx::background();
    let started = Timestamp::now();
    let (healer, mut results) = scripted_healer(
        &ctx,
        started,
        vec![
            (HEALTHY, Ok(drive_result(admin_types::DRIVE_STATE_OK))),
            (OFFLINE, Ok(drive_result(admin_types::DRIVE_STATE_OFFLINE))),
            (GONE, Err(VersionNotFound::default().into())),
            (GONE_KEY, Err(ObjectNotFound::default().into())),
            (UNREADABLE, Err(anyhow!("shards could not be read"))),
        ],
    );
    for (version, success) in [(HEALTHY, true), (OFFLINE, false)] {
        let outcome = healer
            .heal_version("photos", "image.jpg", &stored_version(version, started))
            .await;
        assert!(matches!(outcome, VersionOutcome::Reported));
        let result = results.try_recv().unwrap();
        assert_eq!((result.bytes, result.success), (256, success));
    }
    let outcome = healer
        .heal_version("photos", "image.jpg", &stored_version(GONE, started))
        .await;
    assert!(matches!(outcome, VersionOutcome::NotFound));
    assert!(results.try_recv().is_err());
    let outcome = healer
        .heal_version("photos", "image.jpg", &stored_version(GONE_KEY, started))
        .await;
    assert!(matches!(outcome, VersionOutcome::NotFound));
    assert!(results.try_recv().is_err());
    let outcome = healer
        .heal_version("photos", "image.jpg", &stored_version(UNREADABLE, started))
        .await;
    assert!(matches!(outcome, VersionOutcome::Reported));
    assert!(!results.try_recv().unwrap().success);
}

#[tokio::test]
async fn the_heal_skips_versions_written_after_it_started_and_stops_when_its_result_is_blocked() {
    let ctx = Ctx::background().child();
    let started = Timestamp::now();
    let (healer, mut results) = scripted_healer(&ctx, started, vec![]);
    let future = stored_version(NEWER, started + Duration::from_secs(1));
    let outcome = healer.heal_version("photos", "image.jpg", &future).await;
    assert!(matches!(outcome, VersionOutcome::NotFound));
    let result = results.try_recv().unwrap();
    assert_eq!(result.bytes, 256);
    assert!(result.skipped);

    healer.sink.results.try_send(HealEntryResult::success(1024)).unwrap();
    ctx.cancel();
    let outcome = healer.heal_version("photos", "image.jpg", &future).await;
    assert!(matches!(outcome, VersionOutcome::Canceled));
    assert_eq!(results.try_recv().unwrap().bytes, 1024);
}

#[tokio::test]
async fn a_listing_whose_versions_have_all_disappeared_does_not_advance_the_heal_checkpoint() {
    let ctx = Ctx::background();
    let modified = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let (healer, mut results) = scripted_healer(
        &ctx,
        Timestamp::default(),
        vec![(GONE, Err(VersionNotFound::default().into()))],
    );
    let mut version = new_file_info("image.jpg", 2, 2);
    version.name = "image.jpg".into();
    version.version_id = GONE.into();
    version.mod_time = modified;
    version.erasure.index = 1;
    let mut raw = XlMetaV2::default();
    raw.add_version(version).unwrap();
    let mut entry = MetaCacheEntry {
        name: "image.jpg".into(),
        metadata: raw.append_to(Vec::new()).unwrap(),
        ..Default::default()
    };

    healer.heal_entry("photos", &mut entry).await;

    assert!(results.try_recv().is_err());
}

#[tokio::test]
async fn cancellation_while_reporting_a_failed_unversioned_heal_releases_the_entry() {
    let ctx = Ctx::background().child();
    let stamp = Timestamp::now();
    let (healer, mut results) = scripted_healer(&ctx, stamp, vec![("", Err(StorageError::FaultyDisk.into()))]);
    healer.sink.results.try_send(HealEntryResult::success(40)).unwrap();
    ctx.cancel();
    let versions = [stored_version("", stamp)];

    assert!(healer.heal_versions("photos", "image.jpg", &versions).await.is_none());
    assert_eq!(results.try_recv().unwrap().bytes, 40);
    assert!(results.try_recv().is_err());
}

#[tokio::test]
async fn a_cancelled_listed_version_does_not_publish_a_completed_entry() {
    let ctx = Ctx::background().child();
    let modified = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let (healer, mut results) = scripted_healer(
        &ctx,
        Timestamp::now(),
        vec![(UNREADABLE, Err(StorageError::FaultyDisk.into()))],
    );
    healer.sink.results.try_send(HealEntryResult::success(40)).unwrap();
    let mut version = new_file_info("image.jpg", 2, 2);
    version.name = "image.jpg".into();
    version.version_id = UNREADABLE.into();
    version.mod_time = modified;
    version.erasure.index = 1;
    let mut raw = XlMetaV2::default();
    raw.add_version(version).unwrap();
    let mut entry = MetaCacheEntry {
        name: "image.jpg".into(),
        metadata: raw.append_to(Vec::new()).unwrap(),
        ..Default::default()
    };
    ctx.cancel();

    healer.heal_entry("photos", &mut entry).await;

    assert_eq!(results.try_recv().unwrap().bytes, 40);
    assert!(results.try_recv().is_err());
}

#[tokio::test]
async fn corrupt_listing_metadata_falls_back_to_healing_the_whole_object() {
    let ctx = Ctx::background();
    let (healer, mut results) = scripted_healer(
        &ctx,
        Timestamp::now(),
        vec![
            ("", Ok(drive_result(admin_types::DRIVE_STATE_OK))),
            ("", Err(ObjectNotFound::default().into())),
            ("", Err(VersionNotFound::default().into())),
            ("", Err(anyhow!("object metadata is unreadable"))),
        ],
    );
    let mut entry = MetaCacheEntry {
        name: "image.jpg".into(),
        metadata: vec![1, 2, 3],
        ..Default::default()
    };
    healer.heal_entry("photos", &mut entry).await;
    assert!(results.try_recv().unwrap().success);
    healer.heal_entry("photos", &mut entry).await;
    assert!(results.try_recv().is_err());
    healer.heal_entry("photos", &mut entry).await;
    assert!(results.try_recv().is_err());
    healer.heal_entry("photos", &mut entry).await;
    assert!(!results.try_recv().unwrap().success);
}

#[tokio::test]
async fn only_internal_scratch_entries_and_listing_directories_are_ignored() {
    let ctx = Ctx::background();
    let (healer, mut results) = scripted_healer(&ctx, Timestamp::now(), vec![]);
    let meta = healer.deps.sys.meta();
    let mut scratch = MetaCacheEntry {
        name: "tmp/.trash/old-object".into(),
        metadata: vec![1],
        ..Default::default()
    };
    assert!(healer.is_ignored(meta, &scratch));
    assert!(!healer.is_ignored("photos", &scratch));
    healer.heal_entry(meta, &mut scratch).await;
    let internal_config = MetaCacheEntry {
        name: "config/config.json".into(),
        metadata: vec![1],
        ..Default::default()
    };
    assert!(!healer.is_ignored(meta, &internal_config));
    let mut directory = MetaCacheEntry {
        name: "published/".into(),
        ..Default::default()
    };
    assert!(healer.is_ignored("photos", &directory));
    healer.heal_entry("photos", &mut directory).await;
    assert!(results.try_recv().is_err());
}
