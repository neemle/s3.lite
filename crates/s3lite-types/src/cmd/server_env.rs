//! Process-wide server state the type stems read (hook seam, W3 phase 2).
//!
//! The xl.meta and object-info stems read three facts of the root crate (`globalVersionUnix`,
//! `globalAPIConfig.getObjectMaxVersions()` and the object metadata decrypter). Statics do not move into this crate:
//! instead the stems call [`serverEnv`], and the root installs an implementation of [`ServerEnv`] once at bootstrap
//! (`bootstrap::init_all` -> `cmd::installServerEnv`), the same way `config::storageclass::SetLogOnceHook` works. The
//! endpoint stems no longer use it: they take an explicit `EndpointCtx`, and the byte buffer pool lives in `cmd::byte_pool`.
//!
//! Before an environment is installed (library use, unit tests of this crate) every method answers with the value the
//! static has before the server starts: version stamp `0`, unlimited object versions, no decrypter. The environment is
//! installed at most once; later calls are ignored (the root implementation is stateless and reads the live statics on
//! every call).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::ObjectInfo;
use once_cell::sync::OnceCell;

/// What the type stems need from the running server. Every method has the pre-start default documented in the module.
pub trait ServerEnv: Send + Sync + 'static {
    /// `globalVersionUnix`: the version stamp written into every xl.meta version entry.
    fn version_unix(&self) -> u64 {
        0
    }
    /// `globalAPIConfig.getObjectMaxVersions()`: the limit of versions per object.
    fn object_max_versions(&self) -> i64 {
        i64::MAX
    }
    /// `ObjectInfo::metadataDecrypter`: decrypts `input` (sealed under `base_key`) with the object key of `oi`.
    /// `ssec_key` is the customer key of an SSE-C object (empty for SSE-S3 / SSE-KMS and for a caller that has no key).
    /// Without an installed environment encrypted metadata cannot be decrypted.
    fn decrypt_object_meta(&self, oi: &ObjectInfo, ssec_key: &[u8], base_key: &str, input: Vec<u8>) -> anyhow::Result<Vec<u8>> {
        Err(anyhow::anyhow!("no object metadata decrypter installed"))
    }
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
