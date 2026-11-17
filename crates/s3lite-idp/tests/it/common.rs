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
    let guard = env::LockSetEnv();
    env::SetEnvOn();
    register();
    let mut e = Env { _guard: guard, keys: Vec::new() };
    for (k, v) in pairs {
        e.set(k, v);
    }
    e
}

pub fn clean() -> Env {
    env_with(&[])
}

static REGISTER: Once = Once::new();

/// What the server's `initHelp` registers for the sub-systems of this crate.
fn register() {
    REGISTER.call_once(|| {
        config::RegisterDefaultKVS(HashMap::from([
            (config::IdentityOpenIDSubSys.to_string(), openid::DefaultKVS.clone()),
            (config::IdentityLDAPSubSys.to_string(), ldap::DefaultKVS.clone()),
            (config::IdentityTLSSubSys.to_string(), tls::DefaultKVS.clone()),
            (config::IdentityPluginSubSys.to_string(), plugin::DefaultKVS.clone()),
            (config::PolicyOPASubSys.to_string(), policy::opa::DefaultKVS.clone()),
            (config::PolicyPluginSubSys.to_string(), policy::plugin::DefaultKVS.clone()),
        ]));
        config::RegisterHelpSubSys(HashMap::from([
            (config::IdentityOpenIDSubSys.to_string(), openid::Help.clone()),
            (config::IdentityLDAPSubSys.to_string(), ldap::Help.clone()),
            (config::IdentityTLSSubSys.to_string(), tls::Help.clone()),
            (config::IdentityPluginSubSys.to_string(), plugin::Help.clone()),
            (config::PolicyOPASubSys.to_string(), policy::opa::Help.clone()),
            (config::PolicyPluginSubSys.to_string(), policy::plugin::Help.clone()),
        ]));
    });
}

/// A configuration with the given `subsys[:target] key=value ...` lines applied on top of the defaults.
pub fn cfg(lines: &[&str]) -> Config {
    let mut c = config::New();
    let defaults: HashMap<String, KVS> = config::DefaultKVS.read().clone();
    for l in lines {
        c.SetKVS(l, &defaults).unwrap_or_else(|e| panic!("SetKVS({l}): {e}"));
    }
    c
}

/// A reqwest client that never goes through a proxy (the host may define HTTP(S)_PROXY).
pub fn client() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}
