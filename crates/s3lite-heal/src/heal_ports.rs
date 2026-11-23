//! Typed access to the heal services behind the slots of the process state (`app.heal`): the core only keeps the objects, this
//! crate and the crates above it read the concrete types back here; the composition root installs them with [`install_heal`].
#![warn(unused_must_use)]
use crate::lowered::{
    AllHealState, HealRoutine, HealSequence, MrfState, background_heal_state, new_heal_routine,
    new_heal_state, new_mrf_state,
};
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_service_core::admin_types;
use s3lite_service_core::cmd::{AppState, heal};
use s3lite_service_core::cmd::heal_types::BackgroundHealView;
use s3lite_service_core::cmd::hub_ports::HubSlot;
use s3lite_service_core::cmd::pools_types::BG_HEALING_UUID;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::sync::Arc;

s3lite_service_core::impl_hub_any!(AllHealState, HealRoutine, MrfState);

/// The concrete heal services of a process state.
pub trait HealSlots {
    /// The heal sequences started by the admin API.
    fn all_heal_state(&self) -> Arc<AllHealState>;
    /// The background heal sequences (the always present one).
    fn background_heal_state(&self) -> Arc<AllHealState>;
    /// The routine that heals the queued objects.
    fn background_heal_routine(&self) -> Arc<HealRoutine>;
    /// The queue of partial writes.
    fn mrf_state(&self) -> Arc<MrfState>;
}

impl HealSlots for HealState {
    fn all_heal_state(&self) -> Arc<AllHealState> {
        self.all_heal_state.concrete_now::<AllHealState>().unwrap_or_else(|| {
            install_heal_state(self);
            self.all_heal_state.concrete::<AllHealState>()
        })
    }
    fn background_heal_state(&self) -> Arc<AllHealState> {
        self.background_heal_state.concrete_now::<AllHealState>().unwrap_or_else(|| {
            install_heal_state(self);
            self.background_heal_state.concrete::<AllHealState>()
        })
    }
    fn background_heal_routine(&self) -> Arc<HealRoutine> {
        self.background_heal_routine.concrete_now::<HealRoutine>().unwrap_or_else(|| {
            install_heal_state(self);
            self.background_heal_routine.concrete::<HealRoutine>()
        })
    }
    fn mrf_state(&self) -> Arc<MrfState> {
        self.mrf_state.concrete_now::<MrfState>().unwrap_or_else(|| {
            install_heal_state(self);
            self.mrf_state.concrete::<MrfState>()
        })
    }
}

/// The background heal sequence as the metrics collectors of the core read it.
pub struct BackgroundHealProgress(pub Arc<AllHealState>);

impl BackgroundHealProgress {
    fn sequence(&self) -> Option<Arc<HealSequence>> {
        self.0.get_heal_sequence_by_token(BG_HEALING_UUID).0
    }
}

impl BackgroundHealView for BackgroundHealProgress {
    fn is_running(&self) -> bool {
        self.sequence().is_some()
    }
    fn last_heal_activity(&self) -> Option<s3lite_time::Timestamp> {
        self.sequence().and_then(|sequence| sequence.last_heal_activity())
    }
    fn scanned_items(&self) -> std::collections::HashMap<admin_types::HealItemType, i64> {
        self.sequence().map(|sequence| sequence.get_scanned_items_map()).unwrap_or_default()
    }
    fn healed_items(&self) -> std::collections::HashMap<admin_types::HealItemType, i64> {
        self.sequence().map(|sequence| sequence.get_healed_items_map()).unwrap_or_default()
    }
    fn failed_items(&self) -> std::collections::HashMap<admin_types::HealItemType, i64> {
        self.sequence().map(|sequence| sequence.get_heal_failed_items_map()).unwrap_or_default()
    }
}

/// Installs the heal services of a process state (idempotent: a slot that is already set stays).
pub fn install_heal(app: &AppState) {
    install_heal_state(&app.heal);
}

static HEAL_INSTALL: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

/// The same over the heal context itself; the typed accessors call it when a service was not installed yet (the Go port created these
/// at start), so a state that nobody wired still has them.
pub fn install_heal_state(heal: &HealState) {
    let _one_at_a_time = HEAL_INSTALL.lock();
    if heal.all_heal_state.is_none() {
        heal.all_heal_state.install_concrete(new_heal_state(GLOBAL_CONTEXT.clone(), true));
    }
    if heal.background_heal_state.is_none() {
        heal.background_heal_state.install_concrete(new_heal_state(GLOBAL_CONTEXT.clone(), false));
    }
    if heal.background_heal_routine.is_none() {
        heal.background_heal_routine.install_concrete(Arc::new(new_heal_routine()));
    }
    if heal.mrf_state.is_none() {
        heal.mrf_state.install_concrete(Arc::new(new_mrf_state()));
    }
    if heal.background_view.is_none() {
        heal.background_view.svc_set(Some(Arc::new(BackgroundHealProgress(heal.background_heal_state.concrete::<AllHealState>()))));
    }
}
