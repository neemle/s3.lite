//! AppState context `ilm`: Lifecycle system, expiry and transition state, restore capability.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
use once_cell::sync::Lazy;
use parking_lot::RwLock as PLRwLock;
use crate::internal::config::ilm;

s3lite_state::state_struct! {
    /// Lifecycle system, expiry and transition state, restore capability.
    pub struct IlmState {
        /// globalExpiryState is the per-node instance which manages all ILM expiry tasks.
        /// Was `static globalExpiryState`.
        pub expiry_state: once_cell::sync::Lazy<parking_lot::RwLock<Option<Arc<expiryState>>>> = once_cell::sync::Lazy::new(|| parking_lot::RwLock::new(None));
        /// Was `static globalTransitionState`.
        pub transition_state: once_cell::sync::Lazy<parking_lot::RwLock<Option<Arc<transitionState>>>> = once_cell::sync::Lazy::new(|| parking_lot::RwLock::new(None));
        /// Was `static globalILMIncomplete`.
        pub ilm_incomplete: once_cell::sync::Lazy<Box<ilmIncompleteStats>> = once_cell::sync::Lazy::new(|| newILMIncompleteStats(ilmIncompleteReasons));
        /// Was `static globalLifecycleSys`.
        pub lifecycle_sys: Svc<LifecycleSys> = Svc::new();
        /// Queued restores retry this wait; keep their failures out of delete timeouts.
        /// Was `static globalRestoreLockTimeout`.
        pub restore_lock_timeout: Lazy<Arc<dynamicTimeout>> = Lazy::new(|| newDynamicTimeout(Duration::from_secs(5 * 60), Duration::from_secs(1 * 60)));
        /// Was `static globalILMConfig`.
        pub ilm_config: Lazy<ilmConfig> = Lazy::new(|| ilmConfig {
    mu: PLRwLock::new(()),
    cfg: PLRwLock::new(ilm::Config {
        ExpirationWorkers: 100,
        TransitionWorkers: 100,
        ..Default::default()
    }),
});
        /// Was `static globalRestoreCapability`.
        pub restore_capability: Lazy<restoreCapabilityGate> = Lazy::new(|| restoreCapabilityGate {
    peers: Box::new(notificationRestorePeers),
    turn: tokio::sync::Semaphore::new(1),
    state: parking_lot::Mutex::new((None, Vec::new())),
});
    }
}
