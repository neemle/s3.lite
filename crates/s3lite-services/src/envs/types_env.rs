//! The server facts `s3lite-types` needs. The endpoint stems get them as an explicit [`EndpointCtx`] built by
//! [`withEndpointCtx`] from a process state. (The xl.meta writers get their stamp and version limit from the drive host,
//! `XlStorageHost::xl_meta_settings`, and the object-info stems their decrypter as a parameter, `MetaDecrypter`.)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use crate::cmd::*;
use super::lower::*;
use s3lite_kernel::domain::kernel::set::StringSet;
use std::sync::atomic::Ordering;

/// Runs `f` with the endpoint context of `app`: the listen address and TLS flag, the orchestration flag, the OS signal
/// channel (a pending signal is consumed) and the sink of the resolved domain IPs.
pub fn withEndpointCtx<R>(app: &AppState, f: impl FnOnce(&EndpointCtx) -> R) -> R {
    let signalPending = || app.life.os_signal_ch.1.try_lock().is_ok_and(|mut g| g.try_recv().is_ok());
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

