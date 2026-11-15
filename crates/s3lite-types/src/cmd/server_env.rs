//! Process-wide server state the type stems read (hook seam, W3 phase 2).
//!
//! The endpoint, xl.meta and storage stems used to read a handful of statics of the root crate (`globalSrvPort`,
//! `globalSrvHost`, `globalIsTLS`, `globalVersionUnix`, `globalAPIConfig`, `globalEndpoints`, `globalOSSignalCh`,
//! `globalDomainIPs`, `orchestrated`, the grid byte-buffer pool). Statics do not move into this crate: instead the
//! stems call [`serverEnv`], and the root installs an implementation of [`ServerEnv`] once at bootstrap
//! (`bootstrap::init_all` -> `cmd::installServerEnv`), the same way `config::storageclass::SetLogOnceHook` works.
//!
//! Before an environment is installed (library use, unit tests of this crate) every method answers with the value the
//! static has before the server starts: port `9000`, empty host, no TLS, no signal, version stamp `0`, unlimited
//! object versions, not orchestrated, no pools, a plain heap buffer. The environment is installed at most once; later
//! calls are ignored (the root implementation is stateless and reads the live statics on every call).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::ObjectInfo;
use once_cell::sync::OnceCell;
use s3lite_kernel::domain::kernel::set::StringSet;

/// What the type stems need from the running server. Every method has the pre-start default documented in the module.
pub trait ServerEnv: Send + Sync + 'static {
    /// `globalSrvPort`: the port the server listens on.
    fn srv_port(&self) -> String {
        "9000".to_string()
    }
    /// `globalSrvHost`: the host the server listens on (empty: all interfaces).
    fn srv_host(&self) -> String {
        String::new()
    }
    /// `globalIsTLS`: true when the server was started with TLS.
    fn is_tls(&self) -> bool {
        false
    }
    /// A termination signal is waiting in `globalOSSignalCh` (consumes it, like the non-blocking receive of the Go code).
    fn os_signal_pending(&self) -> bool {
        false
    }
    /// `globalVersionUnix`: the version stamp written into every xl.meta version entry.
    fn version_unix(&self) -> u64 {
        0
    }
    /// `globalAPIConfig.getObjectMaxVersions()`: the limit of versions per object.
    fn object_max_versions(&self) -> i64 {
        i64::MAX
    }
    /// `orchestrated`: running under Kubernetes or Docker (hosts that resolve to localhost are retried).
    fn orchestrated(&self) -> bool {
        false
    }
    /// The command lines of the pools in `globalEndpoints`, in pool order.
    fn pool_cmd_lines(&self) -> Vec<String> {
        Vec::new()
    }
    /// Stores the root-domain IPs of a distributed deployment into `globalDomainIPs`.
    fn set_domain_ips(&self, ips: StringSet) {}
    /// `ObjectInfo::metadataDecrypter` for a request without headers: decrypts `input` (sealed under `base_key`) with the
    /// object key of `oi`. Without an installed environment encrypted metadata cannot be decrypted.
    fn decrypt_object_meta(&self, oi: &ObjectInfo, base_key: &str, input: Vec<u8>) -> anyhow::Result<Vec<u8>> {
        Err(anyhow::anyhow!("no object metadata decrypter installed"))
    }
    /// A zero-length byte buffer with at least `cap` capacity from the grid pool.
    fn get_byte_buffer(&self, cap: usize) -> Vec<u8> {
        Vec::with_capacity(cap)
    }
    /// Returns a buffer taken with [`ServerEnv::get_byte_buffer`] to the pool.
    fn put_byte_buffer(&self, b: Vec<u8>) {}
}

struct PreStartEnv;
impl ServerEnv for PreStartEnv {}

static SERVER_ENV: OnceCell<&'static dyn ServerEnv> = OnceCell::new();
static PRE_START: PreStartEnv = PreStartEnv;

/// Installs the server environment; returns false (and keeps the first one) when one is already installed.
pub fn SetServerEnv(env: &'static dyn ServerEnv) -> bool {
    SERVER_ENV.set(env).is_ok()
}

/// The installed environment, or the pre-start defaults.
pub fn serverEnv() -> &'static dyn ServerEnv {
    match SERVER_ENV.get() {
        Some(e) => *e,
        None => &PRE_START,
    }
}
