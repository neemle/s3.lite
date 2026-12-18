//! Servers in processes of this test binary: two nodes of one distributed setup, whose storage, peer, lock and grid calls
//! answer S3 requests and the admin API, and two sites that replicate each other. All stop on SIGTERM with status 0.
#[path = "../common/server.rs"]
mod server;

#[path = "../common/probe.rs"]
mod probe;

mod admin;
mod bucket;
mod calls;
mod console;
mod data;
mod metrics;
mod node;
mod operations;
mod resync;
mod sites;

use node::Cluster;
use server::TempDir;

#[test]
fn two_nodes_serve_objects_and_the_admin_api_together() {
    let directory = TempDir::new("cluster");
    let cluster = Cluster::start(&directory);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(calls::exercise(&cluster, &directory));
    cluster.stop();
}

#[test]
fn two_sites_replicate_and_report_it() {
    let directory = TempDir::new("sites");
    let cluster = Cluster::sites(&directory);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(sites::exercise(&cluster));
    cluster.stop();
}

/// The process of one node: it does nothing unless the test above started it.
#[test]
fn cluster_node() {
    node::run_if_asked();
}
