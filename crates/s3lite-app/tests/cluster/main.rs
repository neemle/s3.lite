//! Two nodes of one distributed setup, each a process of this test binary: the storage, peer, lock and grid calls between
//! them answer S3 requests and the admin API of one node, and both stop on SIGTERM with status 0.
#[path = "../common/server.rs"]
mod server;

#[path = "../common/probe.rs"]
mod probe;

mod admin;
mod node;
mod calls;

use node::Cluster;
use server::TempDir;

#[test]
fn two_nodes_serve_objects_and_the_admin_api_together() {
    let directory = TempDir::new("cluster");
    let cluster = Cluster::start(&directory);
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    runtime.block_on(calls::exercise(&cluster));
    cluster.stop();
}

/// The process of one node: it does nothing unless the test above started it.
#[test]
fn cluster_node() {
    node::run_if_asked();
}
