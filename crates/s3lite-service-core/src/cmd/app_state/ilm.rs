//! Process-state context `ilm`: Lifecycle system, expiry and transition state, restore capability.
#![warn(unused_must_use)]
use crate::cmd::hub_ports::{ExpiryStateHandle, LifecycleSysHandle, TransitionStateHandle};
use crate::cmd::pools_types::RESTORE_PUBLICATION_DELAYS;
use s3lite_kernel::domain::kernel::dynamic_timeouts::{DynamicTimeout, new_dynamic_timeout};
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_metrics_types::ilm_incomplete::{ILM_INCOMPLETE_REASONS, IlmIncompleteStats, new_ilm_incomplete_stats};
use s3lite_rpc_client::restore_capability::RestoreCapabilityGate;
use s3lite_state::Svc;
use s3lite_types::cmd::restore_attempt::{RESTORE_CLEANUP_TIMEOUT, RESTORE_RECOVERY_DELAYS};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::sync::Arc;
use std::time::Duration;
use std::sync::LazyLock;
use parking_lot::RwLock as PLRwLock;
use crate::internal::config::ilm;

s3lite_state::state_struct! {
    /// Lifecycle system, expiry and transition state, restore capability.
    pub struct IlmState {
        /// globalExpiryState is the per-node instance which manages all ILM expiry tasks.
        /// Was `static globalExpiryState`.
        pub expiry_state: Svc<dyn ExpiryStateHandle> = Svc::new();
        /// Was `static globalTransitionState`.
        pub transition_state: Svc<dyn TransitionStateHandle> = Svc::new();
        /// Was `static globalILMIncomplete`.
        pub ilm_incomplete: std::sync::LazyLock<Box<IlmIncompleteStats>> = std::sync::LazyLock::new(|| new_ilm_incomplete_stats(ILM_INCOMPLETE_REASONS));
        /// Was `static globalLifecycleSys`.
        pub lifecycle_sys: Svc<dyn LifecycleSysHandle> = Svc::new();
        /// Queued restores retry this wait; keep their failures out of delete timeouts.
        /// Was `static globalRestoreLockTimeout`.
        pub restore_lock_timeout: LazyLock<PLRwLock<Arc<DynamicTimeout>>> = LazyLock::new(|| PLRwLock::new(new_dynamic_timeout(Duration::from_secs(5 * 60), Duration::from_secs(1 * 60))));
        /// The waits between the in-memory retries that clear the ongoing marker of a failed restore (the delays of a restart-proof
        /// recovery are not kept: a later POST takes the marker over).
        pub restore_recovery_delays: LazyLock<PLRwLock<Vec<Duration>>> = LazyLock::new(|| PLRwLock::new(RESTORE_RECOVERY_DELAYS.clone()));
        /// The waits between the in-memory retries that settle a restore publication which reached some drives only.
        pub restore_publication_delays: LazyLock<PLRwLock<Vec<Duration>>> = LazyLock::new(|| PLRwLock::new(RESTORE_PUBLICATION_DELAYS.clone()));
        /// How long one status reset or convergence pass of a failed restore may take (restoreCleanupTimeout).
        pub restore_cleanup_timeout: LazyLock<PLRwLock<Duration>> = LazyLock::new(|| PLRwLock::new(RESTORE_CLEANUP_TIMEOUT));
        /// Ends when the server stops: the retries of a failed restore stop with it.
        pub restore_shutdown: LazyLock<s3lite_ctx::Ctx> = LazyLock::new(|| GLOBAL_CONTEXT.child());
        /// Was `static globalILMConfig`.
        pub ilm_config: LazyLock<ilm::IlmConfig> = LazyLock::new(|| ilm::IlmConfig {
    mu: PLRwLock::new(()),
    cfg: PLRwLock::new(ilm::Config {
        expiration_workers: 100,
        transition_workers: 100,
        ..Default::default()
    }),
});
        /// Was `static globalRestoreCapability`.
        pub restore_capability: LazyLock<RestoreCapabilityGate> = LazyLock::new(|| RestoreCapabilityGate {
    turn: tokio::sync::Semaphore::new(1),
    state: parking_lot::Mutex::new((None, Vec::new())),
});
    }
}
