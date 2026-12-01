use super::{HOOKS, HttpHooks, deployment_id, server_version, set_http_hooks};
use crate::internal::logger::TEST_LOGGER_GLOBALS;
use std::sync::Arc;

#[test]
fn logger_reads_the_deployment_id_and_version_from_the_installed_hooks() {
    let _serial = TEST_LOGGER_GLOBALS.lock();
    let original = HOOKS.read().clone();
    set_http_hooks(HttpHooks {
        deployment_id: Arc::new(|| "site-b".into()),
        server_version: Arc::new(|| "RELEASE.test".into()),
    });

    let facts = (deployment_id(), server_version());
    set_http_hooks(original);

    assert_eq!(facts, ("site-b".into(), "RELEASE.test".into()));
}
