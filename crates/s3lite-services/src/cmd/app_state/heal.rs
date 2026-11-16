//! AppState context `heal`: Heal state, background heal routine, MRF.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
use once_cell::sync::Lazy;
use crate::pkg::set;
use crate::internal::config::heal;
use std::time::Duration;

s3lite_state::state_struct! {
    /// Heal state, background heal routine, MRF.
    pub struct HealState {
        /// Was `static newDiskHealingTimeout`.
        pub new_disk_healing_timeout: Lazy<Arc<dynamicTimeout>> = Lazy::new(|| newDynamicTimeout(Duration::from_secs(30), Duration::from_secs(10)));
        /// globalHealConfig heal.Config
        /// Was `static globalHealConfig`.
        pub heal_config: once_cell::sync::Lazy<parking_lot::RwLock<heal::Config>> = once_cell::sync::Lazy::new(|| parking_lot::RwLock::new(heal::Config::default()));
        /// Was `static globalAllHealState`.
        pub all_heal_state: Lazy<Arc<allHealState>> = Lazy::new(|| newHealState(GlobalContext.clone(), true));
        /// The always present healing routine ready to heal objects
        /// Was `static globalBackgroundHealRoutine`.
        pub background_heal_routine: Lazy<Arc<healRoutine>> = Lazy::new(|| Arc::new(newHealRoutine()));
        /// Was `static globalBackgroundHealState`.
        pub background_heal_state: Lazy<Arc<allHealState>> = Lazy::new(|| newHealState(GlobalContext.clone(), false));
        /// Was `static globalMRFState`.
        pub mrf_state: Lazy<Arc<mrfState>> = Lazy::new(|| Arc::new(newMRFState()));
        /// mrfPartialOpHook, when set, receives each partial operation in place of
        /// the queue, so that a test observes what is queued without racing the heal
        /// routines that consume it. Production never sets it.
        /// Was `static mrfPartialOpHook`.
        pub mrf_partial_op_hook: arc_swap::ArcSwapOption<Box<dyn Fn(PartialOperation) + Send + Sync>> = arc_swap::ArcSwapOption::const_empty();
    }
}
