//! What the endpoint resolution reads of the running server: the listen port, host and TLS flag, whether the server runs
//! under an orchestrator, a pending termination signal, and where the resolved domain IPs go. The caller builds one
//! [`EndpointCtx`] from its state and passes it down (it replaced the endpoint half of the `ServerEnv` hook).
//!
//! `EndpointCtx::default()` answers with the values the statics had before the server starts (port 9000, no host, no TLS,
//! not orchestrated, no signal, resolved IPs dropped): library use and unit tests.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_kernel::domain::kernel::set::StringSet;

fn noSignal() -> bool {
    false
}

fn dropDomainIPs(_: StringSet) {}

/// The server facts endpoint resolution depends on (see the module documentation).
pub struct EndpointCtx<'a> {
    /// `globalSrvPort`: the port the server listens on.
    pub srvPort: String,
    /// `globalSrvHost`: the host the server listens on (empty: all interfaces).
    pub srvHost: String,
    /// `globalIsTLS`: true when the server was started with TLS.
    pub isTLS: bool,
    /// `orchestrated`: running under Kubernetes or Docker (hosts that resolve to localhost are retried).
    pub orchestrated: bool,
    /// A termination signal is waiting in `globalOSSignalCh` (consumes it, like the non-blocking receive of the Go code).
    pub osSignalPending: &'a dyn Fn() -> bool,
    /// Stores the root-domain IPs of a distributed deployment (`globalDomainIPs`).
    pub setDomainIPs: &'a dyn Fn(StringSet),
}

impl Default for EndpointCtx<'static> {
    fn default() -> Self {
        EndpointCtx {
            srvPort: "9000".to_string(),
            srvHost: String::new(),
            isTLS: false,
            orchestrated: false,
            osSignalPending: &noSignal,
            setDomainIPs: &dropDomainIPs,
        }
    }
}
