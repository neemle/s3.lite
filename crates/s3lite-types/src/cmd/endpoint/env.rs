//! What the endpoint resolution reads of the running server: the listen port, host and TLS flag, whether the server runs
//! under an orchestrator, a pending termination signal, and where the resolved domain IPs go. The caller builds one
//! [`EndpointCtx`] from its state and passes it down (it replaced the endpoint half of the `ServerEnv` hook).
//!
//! `EndpointCtx::default()` answers with the values the statics had before the server starts (port 9000, no host, no TLS,
//! not orchestrated, no signal, resolved IPs dropped): library use and unit tests.
#![warn(unused_must_use)]
use s3lite_kernel::domain::kernel::set::StringSet;

fn no_signal() -> bool {
    false
}

fn drop_domain_i_ps(_: StringSet) {}

/// The server facts endpoint resolution depends on (see the module documentation).
pub struct EndpointCtx<'a> {
    /// `globalSrvPort`: the port the server listens on.
    pub srv_port: String,
    /// `globalSrvHost`: the host the server listens on (empty: all interfaces).
    pub srv_host: String,
    /// `globalIsTLS`: true when the server was started with TLS.
    pub is_tls: bool,
    /// `orchestrated`: running under Kubernetes or Docker (hosts that resolve to localhost are retried).
    pub orchestrated: bool,
    /// A termination signal is waiting in `globalOSSignalCh` (consumes it, like the non-blocking receive of the Go code).
    pub os_signal_pending: &'a dyn Fn() -> bool,
    /// Stores the root-domain IPs of a distributed deployment (`globalDomainIPs`).
    pub set_domain_i_ps: &'a dyn Fn(StringSet),
    /// `_S3LITE_SERVER_LOCAL`: the host (with its port) of this server in an orchestrated deployment, local without a DNS lookup.
    pub server_local: String,
    /// A reverse proxy is set up in CI (`_S3LITE_REVERSE_PROXY` together with `S3LITE_CI_CD` or `CI`): the same path may
    /// then be served on several ports of one address.
    pub reverse_proxy_ci: bool,
    /// `S3LITE_PUBLIC_IPS` is set: the public IPs are configured and not discovered from the endpoints.
    pub public_ips_configured: bool,
}

impl Default for EndpointCtx<'static> {
    fn default() -> Self {
        EndpointCtx {
            srv_port: "9000".to_string(),
            srv_host: String::new(),
            is_tls: false,
            orchestrated: false,
            os_signal_pending: &no_signal,
            set_domain_i_ps: &drop_domain_i_ps,
            server_local: String::new(),
            reverse_proxy_ci: false,
            public_ips_configured: false,
        }
    }
}
