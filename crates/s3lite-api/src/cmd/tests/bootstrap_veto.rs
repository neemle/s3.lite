//! A node that has not started and finds a peer with another disk format stops at once, naming it: it does not wait for a
//! configuration that will never match.
use super::internode_rig::{Rig, UNREACHABLE_HOST};
use crate::cmd::{AppState, verify_server_system_config};
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_kernel::domain::kernel::vendor::Vendor;
use s3lite_types::cmd::{EndpointCtx, create_server_endpoints};
use s3lite_types::reloc::layout::PoolDisksLayout;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_with_another_prefix_of_internal_metadata_ends_the_check_at_once() {
    let rig = Rig::start("bootstrap-veto").await;
    rig.node.app.cells.rt.set_meta_prefix(MetaPrefix::upstream_of(&Vendor::new("older").unwrap())).expect("the prefix of the peer");
    let arguments = vec![
        "http://127.0.0.1:9000/tmp/s3lite-veto-d1".to_string(),
        "http://127.0.0.1:9000/tmp/s3lite-veto-d2".to_string(),
        format!("http://{}/data1", rig.address()),
        format!("http://{}/data2", rig.address()),
        // two more hosts, so that one matching peer would be enough for the node to go on (it asks for half of its peers)
        format!("{UNREACHABLE_HOST}/data"),
        "http://192.0.2.77:9000/data".to_string(),
    ];
    let layout = PoolDisksLayout { cmdline: arguments.join(" "), layout: vec![arguments] };
    let pools = create_server_endpoints("127.0.0.1:9000", &[layout], false, &EndpointCtx::default()).expect("endpoints").0;
    *rig.node.app.cells.rt.endpoints.write() = pools.clone();
    let node: &'static AppState = Box::leak(Box::new(AppState::new()));
    let _environment = crate::pkg::env::lock_set_env();

    let ctx = Ctx::background().with_timeout(Duration::from_secs(20));
    let started = std::time::Instant::now();
    let error = verify_server_system_config(node, &ctx, &pools, &rig.peer_grid).await.expect_err("the peer has another disk format");
    let text = error.to_string();
    assert!(text.contains("S3LITE_INTERNAL_META_PREFIX") && text.contains("cannot join"), "{text}");
    assert!(started.elapsed() < Duration::from_secs(15), "it did not wait for the deadline");
}
