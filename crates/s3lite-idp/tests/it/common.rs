//! Shared helpers: the process environment and the config registries are global, so every test that reads the
//! environment holds the kernel's env lock through [`env_with`]; configurations are built from text lines like the
//! admin API does.
use s3lite_config::internal::config::{self, Config, KVS};
use s3lite_idp::internal::config::identity::{ldap, openid, plugin, tls};
use s3lite_idp::internal::config::policy;
use s3lite_kernel::pkg::env;
use std::collections::HashMap;
use std::sync::Once;

/// Holds the global env lock; removes every variable it set when dropped.
pub struct Env {
    _guard: parking_lot::MutexGuard<'static, ()>,
    keys: Vec<String>,
}

impl Env {
    pub fn set(&mut self, key: &str, value: &str) {
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::set_var(key, value) };
        self.keys.push(key.to_string());
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        for k in &self.keys {
            // FIXME: Audit that the environment access only happens in single-threaded code.
            unsafe { std::env::remove_var(k) };
        }
    }
}

/// Takes the lock, switches the env lookup on, registers the defaults and sets `pairs`.
pub fn env_with(pairs: &[(&str, &str)]) -> Env {
    let guard = env::lock_set_env();
    env::set_env_on();
    register();
    let mut test_env = Env { _guard: guard, keys: Vec::new() };
    for (k, value) in pairs {
        test_env.set(k, value);
    }
    test_env
}

pub fn clean() -> Env {
    env_with(&[])
}

static REGISTER: Once = Once::new();

/// What the server's `initHelp` registers for the sub-systems of this crate.
fn register() {
    REGISTER.call_once(|| {
        config::register_default_kvs(HashMap::from([
            (config::IDENTITY_OPEN_ID_SUB_SYS.to_string(), openid::DEFAULT_KVS.clone()),
            (config::IDENTITY_LDAP_SUB_SYS.to_string(), ldap::DEFAULT_KVS.clone()),
            (config::IDENTITY_TLS_SUB_SYS.to_string(), tls::DEFAULT_KVS.clone()),
            (config::IDENTITY_PLUGIN_SUB_SYS.to_string(), plugin::DEFAULT_KVS.clone()),
            (config::POLICY_OPA_SUB_SYS.to_string(), policy::opa::DEFAULT_KVS.clone()),
            (config::POLICY_PLUGIN_SUB_SYS.to_string(), policy::plugin::DEFAULT_KVS.clone()),
        ]));
        config::register_help_sub_sys(HashMap::from([
            (config::IDENTITY_OPEN_ID_SUB_SYS.to_string(), openid::HELP.clone()),
            (config::IDENTITY_LDAP_SUB_SYS.to_string(), ldap::HELP.clone()),
            (config::IDENTITY_TLS_SUB_SYS.to_string(), tls::HELP.clone()),
            (config::IDENTITY_PLUGIN_SUB_SYS.to_string(), plugin::HELP.clone()),
            (config::POLICY_OPA_SUB_SYS.to_string(), policy::opa::HELP.clone()),
            (config::POLICY_PLUGIN_SUB_SYS.to_string(), policy::plugin::HELP.clone()),
        ]));
    });
}

/// A configuration with the given `subsys[:target] key=value ...` lines applied on top of the defaults.
pub fn cfg(lines: &[&str]) -> Config {
    let mut test_config = config::new();
    let defaults: HashMap<String, KVS> = config::DEFAULT_KVS.read().clone();
    for line in lines {
        test_config.set_kvs(line, &defaults).unwrap_or_else(|error| panic!("SetKVS({line}): {error}"));
    }
    test_config
}

/// A reqwest client that never goes through a proxy (the host may define HTTP(S)_PROXY).
pub fn client() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

/// Restores the defaults of a sub-system that a test took out of the global registry.
struct Unregistered {
    sub_sys: String,
    defaults: Option<KVS>,
}

impl Drop for Unregistered {
    fn drop(&mut self) {
        if let Some(defaults) = self.defaults.take() {
            config::DEFAULT_KVS.write().insert(self.sub_sys.clone(), defaults);
        }
    }
}

/// Runs `body` while the defaults of `sub_sys` are missing from the global registry (like in a process that never
/// registered them). The registry is shared, so the caller holds the env lock (`held`).
pub fn without_defaults<R>(_held: &Env, sub_sys: &str, body: impl FnOnce() -> R) -> R {
    let _restore = Unregistered { sub_sys: sub_sys.to_string(), defaults: config::DEFAULT_KVS.write().remove(sub_sys) };
    body()
}
