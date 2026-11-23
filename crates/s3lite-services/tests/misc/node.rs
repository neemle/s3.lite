//! Helpers over the temporary drives of a test node.
use s3lite_testkit::services_server::TestServer;
use std::path::PathBuf;

/// The root directories of the drives of the node, in the order of its endpoints.
pub fn drive_paths(server: &TestServer) -> Vec<PathBuf> {
    let pools = server.app.cells.rt.endpoints.read();
    pools.iter().flat_map(|pool| pool.endpoints.iter().map(|endpoint| PathBuf::from(&endpoint.url.path))).collect()
}
