//! Shared helpers: the process environment is global, so every test that reads it holds the kernel's env lock.
use crate::gateway::Gateway;
use s3lite_etcd::pkg::etcd::clientv3;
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
            std::env::remove_var(k);
        }
    }
}

/// Takes the lock, switches the env lookup on and sets `pairs`.
pub fn env_with(pairs: &[(&str, &str)]) -> Env {
    let guard = env::LockSetEnv();
    env::SetEnvOn();
    let mut e = Env {
        _guard: guard,
        keys: Vec::new(),
    };
    for (k, v) in pairs {
        std::env::set_var(k, v);
        e.keys.push(k.to_string());
    }
    e
}

pub fn cfg_for(endpoint: &str) -> clientv3::Config {
    clientv3::Config {
        Endpoints: vec![endpoint.to_string()],
        DialTimeout: Duration::from_secs(2),
        ..Default::default()
    }
}

pub async fn client_for(gw: &Gateway) -> clientv3::Client {
    clientv3::New(cfg_for(&gw.endpoint)).await.unwrap()
}

/// An address that refuses connections.
pub fn dead_endpoint() -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let a = l.local_addr().unwrap();
    drop(l);
    format!("http://{a}")
}
