//! The CoreDNS lookup of the first configuration load, which needs an etcd client: here one over a backend that answers
//! nothing, so that the lookup meets a store that is there or fails to connect, without a cluster.
use s3lite_ctx::Ctx;
use crate::internal::config::dns;
use crate::cmd::AppState;
use std::sync::Arc;
use crate::cmd::ConfigApplier;
use anyhow::Result;
use anyhow::anyhow;
use s3lite_etcd::internal::config::etcd;
use s3lite_kernel::domain::kernel::set;
use s3lite_etcd::{EtcdClient, KvBackend, RawWatch};

struct Silent;

#[async_trait::async_trait]
impl KvBackend for Silent {
    fn endpoints(&self) -> Vec<String> {
        Vec::new()
    }
    async fn range(&self, _key: Vec<u8>, _prefix: bool, _keys_only: bool) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        Err(anyhow!("silent"))
    }
    async fn put(&self, _key: Vec<u8>, _value: Vec<u8>, _lease: i64) -> Result<()> {
        Err(anyhow!("silent"))
    }
    async fn delete(&self, _key: Vec<u8>, _prefix: bool) -> Result<()> {
        Err(anyhow!("silent"))
    }
    async fn grant(&self, _ttl: i64) -> Result<i64> {
        Err(anyhow!("silent"))
    }
    async fn revoke(&self, _lease: i64) -> Result<()> {
        Err(anyhow!("silent"))
    }
    async fn keep_alive(&self, _lease: i64) -> Result<()> {
        Err(anyhow!("silent"))
    }
    async fn watch(&self, _prefix: Vec<u8>) -> Result<Box<dyn RawWatch>> {
        Err(anyhow!("silent"))
    }
    async fn lock(&self, _name: Vec<u8>, _lease: i64) -> Result<()> {
        Err(anyhow!("silent"))
    }
}

fn state_with_domains() -> AppState {
    let state = AppState::new();
    *state.cells.rt.domain_names.write() = vec!["example.com".to_string()];
    let mut addresses = set::new_string_set();
    addresses.add_entry("127.0.0.1".to_string());
    *state.cells.rt.domain_i_ps.write() = addresses;
    state
}

fn with_etcd(state: &AppState) {
    *state.cells.cfg.etcd_client.write() = Some(Arc::new(EtcdClient::with_backend(Arc::new(Silent), "")));
}

#[tokio::test]
async fn the_core_dns_is_not_looked_up_without_domains_addresses_or_an_etcd_client() {
    let (ctx, etcd_cfg) = (Ctx::background(), etcd::Config::default());
    let bare = AppState::new();
    ConfigApplier::new(&bare).lookup_core_dns(&ctx, &etcd_cfg).await;
    assert!(bare.cells.cfg.dns_config.read().is_none());

    let without_etcd = state_with_domains();
    ConfigApplier::new(&without_etcd).lookup_core_dns(&ctx, &etcd_cfg).await;
    assert!(without_etcd.cells.cfg.dns_config.read().is_none());

    let without_domains = AppState::new();
    with_etcd(&without_domains);
    ConfigApplier::new(&without_domains).lookup_core_dns(&ctx, &etcd_cfg).await;
    assert!(without_domains.cells.cfg.dns_config.read().is_none());
}

#[tokio::test]
async fn a_dns_store_that_is_there_is_not_replaced_by_the_core_dns() {
    let (ctx, etcd_cfg) = (Ctx::background(), etcd::Config::default());
    let state = state_with_domains();
    with_etcd(&state);
    let operator = dns::new_operator_dns("http://127.0.0.1:1/dns", Vec::new()).expect("a store of the webhook");
    *state.cells.cfg.dns_config.write() = Some(operator);
    ConfigApplier::new(&state).lookup_core_dns(&ctx, &etcd_cfg).await;
    assert!(state.cells.cfg.dns_config.read().is_some(), "the store stays");
}

#[tokio::test]
async fn a_core_dns_that_cannot_connect_leaves_no_dns_store() {
    let (ctx, etcd_cfg) = (Ctx::background(), etcd::Config::default());
    let state = state_with_domains();
    with_etcd(&state);
    ConfigApplier::new(&state).lookup_core_dns(&ctx, &etcd_cfg).await;
    assert!(state.cells.cfg.dns_config.read().is_none(), "an etcd that is not reachable gives no store");
}
