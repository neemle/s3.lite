use super::*;
use crate::prepare_storage::prepare_storage_tests::dirs::Dirs;
use crate::prepare_storage::prepare_storage_tests::engine_port_tests::sets_without_live_drives;
use crate::prepare_storage::prepare_storage_tests::memory_drive_tests::MemoryDrive;
use crate::xl_storage_host::tests::unmounted_drive;
use s3lite_kernel::domain::kernel::roundtrip::{ReqBody, RoundTripper};
use std::sync::LazyLock;
use std::sync::atomic::Ordering;

fn drive_layout() -> Endpoints {
    Endpoints(["/drive-a", "/drive-b", "/drive-c", "/drive-d"].into_iter().map(|path| new_endpoint(path).unwrap()).collect())
}

#[tokio::test]
async fn a_local_replacement_inherits_the_delete_count_agreed_by_its_set() {
    let modes: [fn() -> bool; 2] = [|| false, || true];
    for mode in modes {
        let mut app = AppState::new();
        app.life.drive_monitoring = LazyLock::new(mode);
        let app = Box::leak(Box::new(app));
        let (ctx, sets) = sets_without_live_drives(ObjectLayerDeps::from_state(app), drive_layout(), 1).await;
        let dirs = Dirs::new("replacement-counters", 1);
        let path = &dirs.paths[0];
        let counter_file = path.join("format.json");
        std::fs::write(&counter_file, b"counter attributes belong to the format file").unwrap();
        let endpoint = new_endpoint(path.to_str().unwrap()).unwrap();
        let host = RootXlStorageHost::of(app);
        let xl = unmounted_drive(host, endpoint, counter_file.to_str().unwrap().into());
        let replacement = new_xl_storage_disk_id_check(xl.clone(), false);
        let disk: Arc<dyn StorageAPI> = replacement.clone();
        let mut infos = vec![DiskInfo::default(); 4];
        infos[0].metrics.total_deletes = 27;
        infos[1].metrics.total_deletes = 27;
        infos[2].metrics.total_deletes = 10;
        let healing = FormatHealing {
            erasure_sets: &sets, ctx: &ctx, storage_disks: &[], ref_format: sets.format.clone(), result: Default::default(),
        };
        healing.track_deletes(&disk, &infos);

        assert_eq!(replacement.total_deletes.load(Ordering::SeqCst), 27);
        let reopened = new_xl_storage_disk_id_check(xl, false);
        assert_eq!(reopened.total_deletes.load(Ordering::SeqCst), 27);
        disk.close().unwrap();
        ctx.cancel();
    }
}

struct NoHttpRequests;

#[async_trait::async_trait]
impl RoundTripper for NoHttpRequests {
    async fn round_trip_streaming(&self, _: ::http::Request<ReqBody>) -> Result<::http::Response<ReqBody>> {
        panic!("constructing a remote drive must not issue an HTTP request")
    }
}

#[tokio::test]
async fn a_remote_replacement_is_published_only_when_the_storage_client_can_be_reopened() {
    use s3lite_grid::internal::grid::{ManagerOptions, new_manager};

    let app = Box::leak(Box::new(AppState::new()));
    let mut endpoints = drive_layout();
    let endpoint = new_endpoint("http://archive-2.invalid:9000/drive-c").unwrap();
    endpoints.0[2] = endpoint.clone();
    let (ctx, sets) = sets_without_live_drives(ObjectLayerDeps::from_state(app), endpoints, 1).await;
    let local = "http://archive-1.invalid:9000".to_string();
    let (_start, blocked) = tokio::sync::watch::channel(false);
    let grid = new_manager(ctx.clone(), ManagerOptions {
        local: local.clone(), hosts: vec![local, endpoint.grid_host()], block_connect: Some(blocked),
        dialer: Some(Arc::new(|_, _| Box::pin(async { panic!("the test grid is paused") }))),
        auth_fn: Some(Arc::new(String::new)), auth_token: Some(Arc::new(|_| Ok(()))),
        ..Default::default()
    }).unwrap();
    app.infra.grid.store(Some(grid));

    let pending = Arc::new(MemoryDrive::with_endpoint(endpoint.clone()));
    let mut format = sets.format.clone();
    format.erasure.this = format.erasure.sets[0][2].clone();
    let formats = [None, None, None, None];
    let errors = [None, None, Some(StorageError::UnformattedDisk.into()), None];
    let mut healing = FormatHealing {
        erasure_sets: &sets, ctx: &ctx, storage_disks: &[], ref_format: sets.format.clone(), result: sets.format_heal_result(&formats, &errors),
    };
    healing.install(pending.clone(), &format, &[]);
    assert!(sets.get_disks(0)()[2].is_none());
    assert_eq!(pending.closes.load(Ordering::SeqCst), 1);
    assert_eq!(healing.result.after.drives[2].state, admin_types::DRIVE_STATE_MISSING);

    app.infra.internode_transport.svc_set(Some(Arc::new(NoHttpRequests)));
    healing.install(pending.clone(), &format, &[]);
    let reopened = sets.get_disks(0)()[2].take().unwrap();
    assert_eq!(reopened.endpoint(), endpoint);
    assert!(!reopened.is_local());
    assert_eq!(pending.closes.load(Ordering::SeqCst), 2);
    assert!(sets.deps.drives.via_endpoint(&endpoint).is_none());
    assert_eq!(healing.result.after.drives[2].state, admin_types::DRIVE_STATE_OK);
    assert_eq!(healing.result.after.drives[2].uuid, format.erasure.this);
    ctx.cancel();
}

#[tokio::test]
async fn the_offline_format_identity_cannot_be_installed_as_a_drive() {
    let (ctx, sets) = sets_without_live_drives(ObjectLayerDeps::standalone(), drive_layout(), 1).await;
    let endpoint = sets.endpoints.endpoints[2].clone();
    let mut offline_layout = sets.format.clone();
    offline_layout.erasure.sets[0][2] = OFFLINE_DISK_UUID.into();
    let mut format = offline_layout.clone();
    format.erasure.this = OFFLINE_DISK_UUID.into();
    let mut healing = FormatHealing {
        erasure_sets: &sets, ctx: &ctx, storage_disks: &[], ref_format: offline_layout, result: Default::default(),
    };
    let drive = Arc::new(MemoryDrive::with_endpoint(endpoint.clone()));
    healing.install(drive, &format, &[]);
    assert!(sets.get_disks(0)()[2].is_none());
    assert!(sets.deps.drives.via_endpoint(&endpoint).is_none());
    ctx.cancel();
}
