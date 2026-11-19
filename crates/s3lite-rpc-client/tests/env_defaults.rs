//! `DefaultRpcClientHost`: the host of a node that has not started. Clients built with it fail with errors, not panics,
//! and a custom host is a value of its own (nothing is installed process-wide, so both live in this binary).
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid;
use s3lite_rpc_client::cmd::{new_peer_rest_client, new_peer_rest_clients, newlock_rest_client};
use s3lite_rpc_client::{DefaultRpcClientHost, RpcClientHost};
use std::sync::Arc;
use std::time::Duration;

struct Custom;

impl RpcClientHost for Custom {
    fn is_tls(&self) -> bool {
        true
    }

    fn drive_max_timeout(&self) -> Duration {
        Duration::from_secs(7)
    }

    fn is_dist_erasure(&self) -> bool {
        true
    }
}

fn gctx() -> grid::Ctx {
    grid::Ctx::from(Ctx::background().to_token())
}

#[test]
fn the_default_host_is_a_node_that_has_not_started() {
    let default_rpc_client_host = DefaultRpcClientHost;
    assert!(!default_rpc_client_host.is_tls(), "plain http");
    assert!(default_rpc_client_host.internode_transport().is_none(), "no transport before the server started");
    assert_eq!((default_rpc_client_host.cached_auth_token())(), "", "no token");
    assert_eq!(default_rpc_client_host.drive_max_timeout(), Duration::from_secs(30), "the config/drive default");
    assert!(default_rpc_client_host.grid().is_none() && default_rpc_client_host.lock_grid().is_none(), "no grid before it started");
    assert!(!default_rpc_client_host.is_dist_erasure(), "single node");
}

#[tokio::test]
async fn clients_without_a_transport_fail_with_errors_not_panics() {
    let host: Arc<dyn RpcClientHost> = Arc::new(DefaultRpcClientHost);
    let peer = new_peer_rest_client(&s3lite_kernel::domain::kernel::net::must_parse_host("127.0.0.1:9"), "", host.clone());
    let error = peer.commit_binary(&gctx()).await.unwrap_err();
    assert!(error.to_string().contains("internode transport is not initialized"), "{error}");

    let endpoint = s3lite_types::cmd::new_endpoint("http://127.0.0.1:9/disk").unwrap();
    let lock = newlock_rest_client(endpoint, host.as_ref());
    assert!(!lock.is_online(), "no lock grid: offline");
    assert_eq!(lock.string(), "", "and no remote to name");
}

#[test]
fn a_custom_host_is_a_value_of_its_own() {
    let (default, custom): (Arc<dyn RpcClientHost>, Arc<dyn RpcClientHost>) = (Arc::new(DefaultRpcClientHost), Arc::new(Custom));
    assert!(custom.is_tls() && !default.is_tls());
    assert_eq!(custom.drive_max_timeout(), Duration::from_secs(7));
    assert_eq!(default.drive_max_timeout(), Duration::from_secs(30));
    assert!(custom.internode_transport().is_none(), "unset methods keep their default");
    // single node: no peers whatever the endpoints are; the distributed flag is the host's
    let eps = s3lite_types::cmd::EndpointServerPools::default();
    let (remote, all) = new_peer_rest_clients(&eps, default);
    assert!(remote.is_empty() && all.is_empty());
}
