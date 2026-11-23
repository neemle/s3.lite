//! The drives of a node at its start: a drive that cannot be opened is asked again every three seconds and joins the node when
//! it comes up.
use super::storage_adapters::count_exits;
use crate::cmd::storage_rest_server::{StorageRESTServer, register_storage_rest_handlers};
use s3lite_config::internal::config::drive;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_services::cmd::{AppState, BucketMetadataRegistry, pools};
use s3lite_types::cmd::endpoint::EndpointServerPools;
use s3lite_xl_storage::host::XlStorageHost;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use crate::internal::grid;
use s3lite_types::cmd::{EndpointCtx, create_server_endpoints};
use s3lite_types::reloc::layout::PoolDisksLayout;
use std::time::Duration;

fn pools_with_drives(directories: &[std::path::PathBuf]) -> EndpointServerPools {
    let arguments: Vec<String> = directories.iter().map(|directory| format!("http://127.0.0.1:9000{}", directory.display())).collect();
    let layout = PoolDisksLayout { cmdline: arguments.join(" "), layout: vec![arguments] };
    create_server_endpoints("127.0.0.1:9000", &[layout], false, &EndpointCtx::default()).expect("endpoints").0
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_that_cannot_be_opened_joins_the_node_when_it_comes_up() {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
    let root = std::env::temp_dir().join(format!("s3lite-start-retry-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let directories: Vec<std::path::PathBuf> = (0..4).map(|drive| root.join(format!("drive{drive}"))).collect();
    for directory in &directories[1..] {
        std::fs::create_dir_all(directory).unwrap();
    }

    // The first drive is a link to nothing: it is no directory, so it cannot be opened until the link is replaced by one. A drive
    // that is no directory is a fatal report, which the hook counts instead of ending the process.
    std::os::unix::fs::symlink(root.join("nothing"), &directories[0]).unwrap();
    count_exits();

    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let pools = pools_with_drives(&directories);
    *app.cells.rt.endpoints.write() = pools.clone();
    let grid = grid::setup_test_grid(1).await.expect("a grid");
    let _router = register_storage_rest_handlers(app, pools, &grid.managers[0]);
    let registered = || app.infra.drives.snapshot().into_iter().flatten().count();
    assert_eq!(registered(), 3, "the drives that are fine are served at once");

    // The drive is asked again every three seconds: it stays out while the first asking finds the link, and joins at the next.
    tokio::time::sleep(Duration::from_millis(3500)).await;
    assert_eq!(registered(), 3, "the drive that cannot be opened is not served");
    std::fs::remove_file(&directories[0]).unwrap();
    std::fs::create_dir_all(&directories[0]).unwrap();
    for _ in 0..200 {
        if registered() == 4 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(registered(), 4, "the drive that came up is served");
    let drive = app.infra.drives.snapshot().into_iter().flatten().next().expect("a drive");
    let server = StorageRESTServer { endpoint: drive.endpoint(), drives: app.infra.drives.clone(), meta: app.cells.rt.meta_prefix(), app };
    assert!(server.storage_with_id("").is_some());
    assert!(server.storage_with_id("any-disk").is_none(), "a drive that was never formatted has no disk id to match");
    grid.cleanup();
    let _ = std::fs::remove_dir_all(&root);
}
