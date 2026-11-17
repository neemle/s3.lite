//! The server facts `s3lite-types` needs. The endpoint stems get them as an explicit [`EndpointCtx`] built by
//! [`withEndpointCtx`] from a process state; the xl.meta and object-info stems still read the three remaining facts
//! (release stamp, max versions, metadata decrypter) through the `ServerEnv` hook (`s3lite_types::cmd::server_env`),
//! installed once from `init_all`; the implementation is stateless and reads the live statics.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::cmd::*;
use super::lower::*;
use s3lite_types::cmd::server_env::{ServerEnv, SetServerEnv};
use s3lite_kernel::domain::kernel::set::StringSet;
use std::sync::atomic::Ordering;

/// Runs `f` with the endpoint context of `app`: the listen address and TLS flag, the orchestration flag, the OS signal
/// channel (a pending signal is consumed) and the sink of the resolved domain IPs.
pub fn withEndpointCtx<R>(app: &AppState, f: impl FnOnce(&EndpointCtx) -> R) -> R {
    let signalPending = || app.life.os_signal_ch.1.try_lock().map(|mut g| g.try_recv().is_ok()).unwrap_or(false);
    let setDomainIPs = |ips: StringSet| *app.rt.domain_i_ps.write() = ips;
    let ctx = EndpointCtx {
        srvPort: app.rt.srv_port.read().clone(),
        srvHost: app.rt.srv_host.read().clone(),
        isTLS: app.rt.is_tls.load(Ordering::SeqCst),
        orchestrated: *orchestrated,
        osSignalPending: &signalPending,
        setDomainIPs: &setDomainIPs,
    };
    f(&ctx)
}

struct RootServerEnv {
    app: &'static AppState,
}

impl ServerEnv for RootServerEnv {
    fn version_unix(&self) -> u64 {
        self.app.rt.version_unix.load(Ordering::SeqCst)
    }

    fn object_max_versions(&self) -> i64 {
        self.app.cfg.api_config.getObjectMaxVersions()
    }

    fn decrypt_object_meta(&self, oi: &ObjectInfo, ssec_key: &[u8], base_key: &str, input: Vec<u8>) -> anyhow::Result<Vec<u8>> {
        decryptObjectMetaNoHeader(oi, ssec_key, base_key, input)
    }
}

/// Hands the given process state to `s3lite-types`; false when an environment was installed before.
pub fn install_server_env(app: &'static AppState) -> bool {
    SetServerEnv(Box::leak(Box::new(RootServerEnv { app })))
}
