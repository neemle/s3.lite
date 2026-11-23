//! The server facts `s3lite-types` needs. The endpoint stems get them as an explicit [`EndpointCtx`] built by
//! [`withEndpointCtx`] from a process state. (The xl.meta writers get their stamp and version limit from the drive host,
//! `XlStorageHost::xl_meta_settings`, and the object-info stems their decrypter as a parameter, `MetaDecrypter`.)
#![warn(unused_must_use)]
use crate::cmd::app_state::{life, rt};
use crate::cmd::hub_ports::{LifecycleSysHandle, ReplicationStatsReports};
use crate::cmd::lowered::ORCHESTRATED;
use s3lite_bucket_types::bucket_meta_ports::{
    BucketEncryptionQueries, BucketMetadataStore, BucketObjectLockQueries, BucketPolicyQueries,
    BucketQuotaQueries, BucketVersioningQueries,
};
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_types::cmd::endpoint::EndpointCtx;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_config::internal::config::ENV_PUBLIC_I_PS;
use s3lite_kernel::domain::kernel::set::StringSet;
use s3lite_kernel::pkg::env;
use std::sync::atomic::Ordering;

/// Runs `f` with the endpoint context of `app`: the listen address and TLS flag, the orchestration flag, the OS signal
/// channel (a pending signal is consumed) and the sink of the resolved domain IPs.
pub fn with_endpoint_ctx<R>(life: &LifeState, rt: &RuntimeState, f: impl FnOnce(&EndpointCtx) -> R) -> R {
    let signal_pending = || life.os_signal_ch.1.try_lock().is_ok_and(|mut receiver| receiver.try_recv().is_ok());
    let set_domain_i_ps = |ips: StringSet| *rt.domain_i_ps.write() = ips;
    let ctx = EndpointCtx {
        srv_port: rt.srv_port.read().clone(),
        srv_host: rt.srv_host.read().clone(),
        is_tls: rt.is_tls.load(Ordering::SeqCst),
        orchestrated: *ORCHESTRATED,
        os_signal_pending: &signal_pending,
        set_domain_i_ps: &set_domain_i_ps,
        server_local: env::get_value("_S3LITE_SERVER_LOCAL", ""),
        reverse_proxy_ci: env::get_value("_S3LITE_REVERSE_PROXY", "") != ""
            && (env::get_value("S3LITE_CI_CD", "") != "" || env::get_value("CI", "") != ""),
        public_ips_configured: env::get_value(ENV_PUBLIC_I_PS, "") != "",
    };
    f(&ctx)
}

