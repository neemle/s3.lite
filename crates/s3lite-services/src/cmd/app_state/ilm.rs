//! AppState context `ilm`: Lifecycle system, expiry and transition state, restore capability.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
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
        pub expiry_state: std::sync::LazyLock<parking_lot::RwLock<Option<Arc<expiryState>>>> = std::sync::LazyLock::new(|| parking_lot::RwLock::new(None));
        /// Was `static globalTransitionState`.
        pub transition_state: std::sync::LazyLock<parking_lot::RwLock<Option<Arc<transitionState>>>> = std::sync::LazyLock::new(|| parking_lot::RwLock::new(None));
        /// Was `static globalILMIncomplete`.
        pub ilm_incomplete: std::sync::LazyLock<Box<ilmIncompleteStats>> = std::sync::LazyLock::new(|| newILMIncompleteStats(ilmIncompleteReasons));
        /// Was `static globalLifecycleSys`.
        pub lifecycle_sys: Svc<LifecycleSys> = Svc::new();
        /// Queued restores retry this wait; keep their failures out of delete timeouts.
        /// Was `static globalRestoreLockTimeout`.
        pub restore_lock_timeout: LazyLock<Arc<dynamicTimeout>> = LazyLock::new(|| newDynamicTimeout(Duration::from_secs(5 * 60), Duration::from_secs(1 * 60)));
        /// Was `static globalILMConfig`.
        pub ilm_config: LazyLock<ilmConfig> = LazyLock::new(|| ilmConfig {
    mu: PLRwLock::new(()),
    cfg: PLRwLock::new(ilm::Config {
        ExpirationWorkers: 100,
        TransitionWorkers: 100,
        ..Default::default()
    }),
});
        /// Was `static globalRestoreCapability`.
        pub restore_capability: LazyLock<restoreCapabilityGate> = LazyLock::new(|| restoreCapabilityGate {
    peers: Box::new(notificationRestorePeers),
    turn: tokio::sync::Semaphore::new(1),
    state: parking_lot::Mutex::new((None, Vec::new())),
});
    }
}
