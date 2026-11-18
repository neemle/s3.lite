//! AppState context `ilm`: Lifecycle system, expiry and transition state, restore capability.
#![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
use std::sync::LazyLock;
use parking_lot::RwLock as PLRwLock;
use crate::internal::config::ilm;

s3lite_state::state_struct! {
    /// Lifecycle system, expiry and transition state, restore capability.
    pub struct IlmState {
        /// globalExpiryState is the per-node instance which manages all ILM expiry tasks.
        /// Was `static globalExpiryState`.
        pub expiry_state: std::sync::LazyLock<parking_lot::RwLock<Option<Arc<ExpiryState>>>> = std::sync::LazyLock::new(|| parking_lot::RwLock::new(None));
        /// Was `static globalTransitionState`.
        pub transition_state: std::sync::LazyLock<parking_lot::RwLock<Option<Arc<TransitionState>>>> = std::sync::LazyLock::new(|| parking_lot::RwLock::new(None));
        /// Was `static globalILMIncomplete`.
        pub ilm_incomplete: std::sync::LazyLock<Box<IlmIncompleteStats>> = std::sync::LazyLock::new(|| new_ilm_incomplete_stats(ILM_INCOMPLETE_REASONS));
        /// Was `static globalLifecycleSys`.
        pub lifecycle_sys: Svc<LifecycleSys> = Svc::new();
        /// Queued restores retry this wait; keep their failures out of delete timeouts.
        /// Was `static globalRestoreLockTimeout`.
        pub restore_lock_timeout: LazyLock<Arc<DynamicTimeout>> = LazyLock::new(|| new_dynamic_timeout(Duration::from_secs(5 * 60), Duration::from_secs(1 * 60)));
        /// Was `static globalILMConfig`.
        pub ilm_config: LazyLock<IlmConfig> = LazyLock::new(|| IlmConfig {
    mu: PLRwLock::new(()),
    cfg: PLRwLock::new(ilm::Config {
        expiration_workers: 100,
        transition_workers: 100,
        ..Default::default()
    }),
});
        /// Was `static globalRestoreCapability`.
        pub restore_capability: LazyLock<RestoreCapabilityGate> = LazyLock::new(|| RestoreCapabilityGate {
    peers: Box::new(notification_restore_peers),
    turn: tokio::sync::Semaphore::new(1),
    state: parking_lot::Mutex::new((None, Vec::new())),
});
    }
}
