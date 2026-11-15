//! The environment hook (own test binary: the hook is process-wide and write-once, so the "nothing installed" state can
//! only be observed here, before anything installs one).
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid;
use s3lite_rpc_client::cmd::{newPeerRESTClient, newlockRESTClient};
use s3lite_rpc_client::{env, set_env, RpcClientEnv};
use std::sync::Arc;
use std::time::Duration;

struct Custom;

impl RpcClientEnv for Custom {
    fn is_tls(&self) -> bool {
        true
    }

    fn drive_max_timeout(&self) -> Duration {
        Duration::from_secs(7)
    }
}

struct Other;
impl RpcClientEnv for Other {}

fn gctx() -> grid::Ctx {
    grid::Ctx::from(Ctx::background().to_token())
}

fn assert_defaults() {
    let e = env();
    assert!(!e.is_tls(), "plain http");
    assert!(
        e.internode_transport().is_none(),
        "no transport before the server started"
    );
    assert_eq!((e.cached_auth_token())(), "", "no token");
    assert_eq!(
        e.drive_max_timeout(),
        Duration::from_secs(30),
        "the config/drive default"
    );
    assert!(
        e.grid().is_none() && e.lock_grid().is_none(),
        "no grid before it started"
    );
    assert!(!e.is_dist_erasure(), "single node");
}

async fn clients_without_environment_fail_with_errors_not_panics() {
    let peer = newPeerRESTClient(&s3lite_kernel::domain::kernel::net::MustParseHost("127.0.0.1:9"), "");
    let err = peer.CommitBinary(&gctx()).await.unwrap_err();
    assert!(
        err.to_string().contains("internode transport is not initialized"),
        "{err}"
    );

    let ep = s3lite_types::cmd::NewEndpoint("http://127.0.0.1:9/disk").unwrap();
    let lock = newlockRESTClient(ep);
    assert!(!lock.IsOnline(), "no lock grid: offline");
    assert_eq!(lock.String(), "", "and no remote to name");
}

fn install_is_write_once() {
    assert!(set_env(Box::leak(Box::new(Custom))), "the first install wins");
    assert!(!set_env(Box::leak(Box::new(Other))), "a second install is refused");
    assert!(env().is_tls(), "and the first stays in force");
    assert_eq!(env().drive_max_timeout(), Duration::from_secs(7));
    assert!(
        env().internode_transport().is_none(),
        "unset methods keep their default"
    );
    let _: Arc<dyn RpcClientEnv> = Arc::new(Other);
}

#[tokio::test]
async fn defaults_then_first_install_wins() {
    assert_defaults();
    clients_without_environment_fail_with_errors_not_panics().await;
    install_is_write_once();
}
