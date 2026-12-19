use super::*;
use crate::restore_stage::drive_tests::{Check, Rename, RestoreDrive};
use std::io::{self, Cursor};
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, ReadBuf};

const BUCKET: &str = "archive";
const OBJECT: &str = "backups/report";
const BLOCK_SIZE: i64 = 8;

fn offline_set() -> ErasureObjects {
    ErasureObjects {
        set_drive_count: 4,
        default_parity_count: 2,
        set_index: 0,
        pool_index: 0,
        get_disks: Arc::new(|| vec![None; 4]),
        get_lockers: Arc::new(|| panic!("staging must run before locking")),
        get_endpoints: Arc::new(Vec::new),
        get_endpoint_strings: Arc::new(Vec::new),
        ns_mutex: new_ns_lock(false),
        deps: ObjectLayerDeps::standalone(),
    }
}

fn one_part(part_size: i64) -> FileInfo {
    FileInfo {
        volume: BUCKET.into(),
        name: OBJECT.into(),
        size: part_size,
        parts: vec![ObjectPartInfo {
            number: 1,
            size: part_size,
            ..Default::default()
        }],
        erasure: ErasureInfo {
            data_blocks: 2,
            parity_blocks: 2,
            block_size: BLOCK_SIZE,
            distribution: vec![3, 1, 4, 2],
            ..Default::default()
        },
        ..Default::default()
    }
}

fn stage_plan<'a>(set: &'a ErasureObjects, ctx: &'a Ctx, part_size: i64) -> StagePlan<'a> {
    StagePlan {
        erasure_objects: set,
        ctx,
        bucket: BUCKET,
        object: OBJECT,
        file_info: one_part(part_size),
        disks: set.get_disks(),
        erasure: new_erasure(ctx, 2, 2, BLOCK_SIZE).unwrap(),
        write_quorum: 3,
        state: RestoreStage {
            tmp_id: "restore-attempt".into(),
            data_dir: "staged-copy".into(),
            ..Default::default()
        },
    }
}

fn install_drives(plan: &mut StagePlan<'_>, checks: [Check; 4]) {
    plan.disks = checks
        .into_iter()
        .map(|check| {
            Some(Arc::new(RestoreDrive::new(plan.file_info.clone(), Rename::Publish, check, "")) as Arc<dyn StorageAPI>)
        })
        .collect();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_empty_copy_checks_every_slot_and_reports_missing_write_quorum() {
    let set = offline_set();
    let ctx = Ctx::background();
    let mut plan = stage_plan(&set, &ctx, 0);
    install_drives(
        &mut plan,
        [Check::LostPart, Check::LostPart, Check::CheckFiles, Check::CheckFiles],
    );
    let mut source = Cursor::new(&b""[..]);

    let error = plan.stage_tier_copy(&mut source).await.unwrap_err();

    let quorum = error
        .downcast_ref::<InsufficientWriteQuorum>()
        .expect("the staging check reports write quorum");
    assert_eq!((quorum.bucket.as_str(), quorum.object.as_str()), (BUCKET, OBJECT));
    assert_eq!(plan.state.staged, [false, true, false, true]);
    assert_eq!(source.position(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn trailing_tier_bytes_fail_before_recording_staged_slots() {
    let set = offline_set();
    let ctx = Ctx::background();
    let mut plan = stage_plan(&set, &ctx, 0);
    install_drives(&mut plan, std::array::from_fn(|_| Check::CheckFiles));
    let mut source = Cursor::new(&b"extra"[..]);

    let error = plan.stage_tier_copy(&mut source).await.unwrap_err();

    let state = error
        .downcast_ref::<InvalidObjectState>()
        .expect("trailing bytes invalidate the tier copy");
    assert_eq!((state.bucket.as_str(), state.object.as_str()), (BUCKET, OBJECT));
    assert!(plan.state.staged.is_empty());
    assert_eq!(source.position(), 1);
}

#[tokio::test]
async fn an_offline_part_stops_at_its_declared_length() {
    let set = offline_set();
    let ctx = Ctx::background();
    let mut plan = stage_plan(&set, &ctx, 3);
    let mut source = Cursor::new(&b"abcdef"[..]);

    let error = plan.stage_tier_copy(&mut source).await.unwrap_err();

    let quorum = error
        .downcast_ref::<InsufficientWriteQuorum>()
        .expect("encoding cannot write any of the shards");
    assert_eq!((quorum.bucket.as_str(), quorum.object.as_str()), (BUCKET, OBJECT));
    assert_eq!(source.position(), 3);
    assert!(plan.state.staged.is_empty());
}

// The shard files of a part are laid out before anything is written: a part no shard file can hold, and a coding that
// has no layout, stop the staging there.
#[tokio::test]
async fn a_part_without_a_shard_layout_stops_the_staging_before_any_write() {
    let set = offline_set();
    let ctx = Ctx::background();
    let mut plans = [stage_plan(&set, &ctx, -2), stage_plan(&set, &ctx, 3)];
    plans[1].erasure = Erasure::default();
    for plan in plans.iter_mut() {
        let mut source = Cursor::new(&b"abcdef"[..]);
        let error = plan.stage_tier_copy(&mut source).await.unwrap_err();
        assert!(error.downcast_ref::<InsufficientWriteQuorum>().is_none(), "{error:#}");
        assert_eq!(source.position(), 0);
        assert!(plan.state.staged.is_empty());
    }
}

struct FaultingReader;

impl AsyncRead for FaultingReader {
    fn poll_read(self: Pin<&mut Self>, _cx: &mut Context<'_>, _buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Err(io::Error::other("tier reader failed")))
    }
}

#[tokio::test]
async fn a_parts_read_error_reaches_the_caller_before_a_slot_check() {
    let set = offline_set();
    let ctx = Ctx::background();
    let mut plan = stage_plan(&set, &ctx, 3);

    let error = plan.stage_tier_copy(&mut FaultingReader).await.unwrap_err();

    let error = error.downcast_ref::<io::Error>().expect("the reader error is retained");
    assert_eq!(error.kind(), io::ErrorKind::Other);
    assert_eq!(error.to_string(), "tier reader failed");
    assert!(plan.state.staged.is_empty());
}
