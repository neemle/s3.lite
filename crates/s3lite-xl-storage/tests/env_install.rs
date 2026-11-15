//! Installing an environment: the install is process-wide and happens once, so this binary holds exactly one test.
use s3lite_xl_storage::env::{env, set_env, XlStorageEnv};

struct Mine;
#[async_trait::async_trait]
impl XlStorageEnv for Mine {
    fn local_node_name(&self) -> String {
        "mine".into()
    }
}
static MINE: Mine = Mine;
static OTHER: Mine = Mine;

#[test]
fn an_installed_environment_replaces_the_defaults_and_the_first_install_wins() {
    assert_eq!(env().local_node_name(), "", "before the install the defaults answer");
    assert!(set_env(&MINE));
    assert_eq!(env().local_node_name(), "mine");
    assert!(!set_env(&OTHER), "the second install is refused");
    assert_eq!(
        env().inline_block(),
        128 * 1024,
        "methods the environment does not override keep their defaults"
    );
}
