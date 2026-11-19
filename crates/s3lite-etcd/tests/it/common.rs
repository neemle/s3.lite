//! Shared helpers: the process environment is global, so every test that reads it holds the kernel's env lock.
use crate::gateway::Gateway;
use s3lite_etcd::internal::config::dns::{self, EtcdOption, Store};
use s3lite_etcd::EtcdConfig;
use std::sync::Arc;
use s3lite_kernel::pkg::env;
use std::time::Duration;

/// Holds the global env lock; removes every variable it set when dropped.
pub struct Env {
    _guard: parking_lot::MutexGuard<'static, ()>,
    keys: Vec<String>,
}

impl Drop for Env {
    fn drop(&mut self) {
        for k in &self.keys {
            // FIXME: Audit that the environment access only happens in single-threaded code.
            unsafe { std::env::remove_var(k) };
        }
    }
}

/// Takes the lock, switches the env lookup on and sets `pairs`.
pub fn env_with(pairs: &[(&str, &str)]) -> Env {
    let guard = env::lock_set_env();
    env::set_env_on();
    let mut test_env = Env {
        _guard: guard,
        keys: Vec::new(),
    };
    for (k, value) in pairs {
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::set_var(k, value) };
        test_env.keys.push(k.to_string());
    }
    test_env
}

pub fn cfg_for(endpoint: &str) -> EtcdConfig {
    EtcdConfig { endpoints: vec![endpoint.to_string()], dial_timeout: Duration::from_secs(2), ..Default::default() }
}

/// The CoreDNS store over the in-memory etcd.
pub async fn core_dns(gw: &Gateway, setters: Vec<EtcdOption>) -> anyhow::Result<Arc<dyn Store>> {
    dns::new_core_dns_with(gw.client(""), setters)
}

/// An address that refuses connections.
pub fn dead_endpoint() -> String {
    let tcp_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let local_addr = tcp_listener.local_addr().unwrap();
    drop(tcp_listener);
    format!("http://{local_addr}")
}
