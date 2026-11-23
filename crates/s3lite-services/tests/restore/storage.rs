//! Opening the drives of a node: local ones from a directory, remote ones over the grid.
use s3lite_services::cmd::ObjectLayerDepsFromState;
use s3lite_services::cmd::{ObjectLayerDeps, StorageOpts};
use s3lite_services::internal::grid::setup_test_grid;
use s3lite_testkit::services_server::TestServer;
use s3lite_types::cmd::Endpoint;

fn endpoint(host: &str, path: &str, is_local: bool) -> Endpoint {
    Endpoint { url: s3lite_urlkit::URL { scheme: "http".to_string(), host: host.to_string(), path: path.to_string(), ..Default::default() }, is_local, ..Default::default() }
}

fn options() -> StorageOpts {
    StorageOpts { clean_up: false, health_check: false }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_local_drive_that_is_no_directory_is_refused() {
    let server = TestServer::start("storage-local").await;
    let file = std::env::temp_dir().join(format!("s3lite-storage-local-{}", std::process::id()));
    std::fs::write(&file, b"not a drive").expect("file");
    let engine = ObjectLayerDeps::from_state(server.app).engine.clone();
    let refused = engine.new_storage_api(endpoint("", file.to_str().unwrap(), true), options());
    assert!(refused.is_err());
    std::fs::remove_file(&file).expect("cleanup");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_remote_drive_needs_the_grid_and_is_opened_over_it() {
    let server = TestServer::start("storage-remote").await;
    let engine = ObjectLayerDeps::from_state(server.app).engine.clone();
    let before_the_grid = engine.new_storage_api(endpoint("127.0.0.1:9", "/data", false), options());
    let error = before_the_grid.err().expect("the grid is not up");
    assert!(error.to_string().contains("grid manager"), "{error:#}");

    let grid = setup_test_grid(2).await.expect("grid");
    server.app.infra.grid.store(Some(grid.managers[0].clone()));
    *server.app.infra.internode_transport.write() = Some(s3lite_services::internal::http::DEFAULT_TRANSPORT.clone());
    let peer = grid.hosts[1].trim_start_matches("http://").to_string();
    let drive = engine.new_storage_api(endpoint(&peer, "/data", false), options()).expect("a remote drive");
    assert!(!drive.is_local());
    let unknown = engine.new_storage_api(endpoint("10.255.255.1:9", "/data", false), options());
    assert!(unknown.is_err(), "no connection to a host that is not in the grid");
    grid.cleanup();
}
