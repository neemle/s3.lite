use super::super::administration_tests::get_report;
use super::super::test_support::local_iam;
use crate::internal::config::policy::plugin;
use crate::pkg::net::parse_httpurl;
use reqwest::dns::{Name, Resolve, Resolving};
use std::future::{Ready, ready};
use std::sync::Arc;

#[tokio::test]
async fn an_external_decision_takes_precedence_over_local_authorization() {
    let iam = local_iam();
    let unknown = get_report("unknown-reader", "reports");
    let no_plugin: Option<Ready<anyhow::Result<bool>>> = None;
    assert!(!iam.is_allowed_with_plugin(unknown.clone(), no_plugin).await);
    assert!(iam.is_allowed_with_plugin(unknown, Some(ready(Ok(true)))).await);

    let mut owner = get_report("unit-root", "reports");
    owner.is_owner = true;
    assert!(iam.is_allowed(owner.clone()).await);
    assert!(!iam.is_allowed_with_plugin(owner.clone(), Some(ready(Ok(false)))).await);
    let error = anyhow::anyhow!("authorization plugin unavailable");
    assert!(!iam.is_allowed_with_plugin(owner, Some(ready(Err(error)))).await);
}

struct UnavailablePluginDns;

impl Resolve for UnavailablePluginDns {
    fn resolve(&self, name: Name) -> Resolving {
        assert_eq!(name.as_str(), "authorization.invalid");
        Box::pin(ready(Err(std::io::Error::other("policy endpoint unavailable").into())))
    }
}

#[tokio::test]
async fn the_configured_plugin_fails_closed_when_its_host_cannot_be_resolved() {
    let iam = local_iam();
    let transport = reqwest::Client::builder()
        .no_proxy()
        .dns_resolver(Arc::new(UnavailablePluginDns))
        .build()
        .unwrap();
    let plugin = plugin::new(plugin::Args {
        url: Some(parse_httpurl("http://authorization.invalid/decide").unwrap()),
        transport: Some(transport),
        ..Default::default()
    })
    .unwrap();
    iam.auth.iam.set_authz_plugin(Some(Arc::new(plugin)));

    let mut owner = get_report("unit-root", "reports");
    owner.is_owner = true;
    assert!(iam.is_allowed_locally(owner.clone()).await);
    assert!(!iam.is_allowed(owner).await);
}
