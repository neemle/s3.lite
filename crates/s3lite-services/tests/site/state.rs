//! The state of the setup on the drives: how a site reads it when it starts.
use crate::fixture::{Linked, linked, system};
use s3lite_ctx::Ctx;
use s3lite_testkit::site_pair::SiteNode;
use std::sync::Arc;
use std::time::Duration;

const STATE_FILE: &str = "config/site-replication/state.json";

async fn initialize(site: &SiteNode) -> anyhow::Result<()> {
    site.server.app.repl.site_replication_sys.clone().expect("the site replication system").initialize(&Ctx::background(), site.server.objects()).await
}

async fn write_state(site: &SiteNode, document: &str) {
    let meta = site.server.app.rt.sys_dirs().meta().to_string();
    site.server.put_object(&meta, STATE_FILE, document.as_bytes()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_without_a_saved_state_starts_without_a_setup() {
    let site = SiteNode::start("state-none").await;
    initialize(&site).await.unwrap();
    assert!(!system(&site).is_enabled());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_reads_its_setup_back_from_the_drives() {
    let Linked { first, second, .. } = linked("state-reload").await;
    let before = system(&second).get_cluster_info().await.unwrap();
    initialize(&second).await.unwrap();
    let after = system(&second).get_cluster_info().await.unwrap();
    assert_eq!(after.sites.len(), before.sites.len());
    assert!(system(&first).is_enabled());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_state_that_cannot_be_read_is_retried_instead_of_dropped() {
    let Linked { second, .. } = linked("state-unreadable").await;
    for broken in ["{", r#"{"version":9,"srState":{}}"#, r#"{"version":1,"srState":[]}"#] {
        write_state(&second, broken).await;
        let attempt = tokio::time::timeout(Duration::from_millis(300), initialize(&second)).await;
        assert!(attempt.is_err(), "the start waits for a readable state: {broken}");
        assert!(system(&second).is_enabled(), "the state in memory is kept");
    }
}
