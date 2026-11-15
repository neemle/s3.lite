//! Installing an environment: the first install wins, later installs are ignored, and the engine hooks then answer from
//! the installed implementation. (Own test binary: the environment is process-wide.)
use s3lite_erasure::env::{env, set_env, storageOpts, EngineEnv};
use s3lite_ports::cmd::StorageAPI;
use s3lite_types::cmd::{Endpoint, NewEndpoint};
use std::sync::Arc;
use std::time::Duration;

struct First;
impl EngineEnv for First {
    fn drive_max_timeout(&self) -> Duration {
        Duration::from_secs(7)
    }
    fn new_storage_api(&self, endpoint: Endpoint, opts: storageOpts) -> anyhow::Result<Arc<dyn StorageAPI>> {
        Err(anyhow::anyhow!(
            "first env saw {} cleanUp={}",
            endpoint.Host,
            opts.cleanUp
        ))
    }
}
struct Second;
impl EngineEnv for Second {
    fn drive_max_timeout(&self) -> Duration {
        Duration::from_secs(99)
    }
}
static FIRST: First = First;
static SECOND: Second = Second;

#[test]
fn the_first_install_wins_and_hooks_reach_it() {
    assert!(set_env(&FIRST), "first install is accepted");
    assert!(!set_env(&SECOND), "a second install is refused");
    assert_eq!(env().drive_max_timeout(), Duration::from_secs(7));
    let ep = NewEndpoint("/tmp/s3lite-er-env").unwrap();
    let err = env()
        .new_storage_api(
            ep,
            storageOpts {
                cleanUp: true,
                healthCheck: false,
            },
        )
        .err()
        .expect("the first env refuses");
    assert!(err.to_string().contains("cleanUp=true"), "{err}");
}
