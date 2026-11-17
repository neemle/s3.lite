//! AppState context `heal`: Heal state, background heal routine, MRF.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
use std::sync::LazyLock;
use crate::pkg::set;
use crate::internal::config::heal;
use std::time::Duration;

s3lite_state::state_struct! {
    /// Heal state, background heal routine, MRF.
    pub struct HealState {
        /// Was `static newDiskHealingTimeout`.
        pub new_disk_healing_timeout: LazyLock<Arc<dynamicTimeout>> = LazyLock::new(|| newDynamicTimeout(Duration::from_secs(30), Duration::from_secs(10)));
        /// globalHealConfig heal.Config
        /// Was `static globalHealConfig`.
        pub heal_config: std::sync::LazyLock<parking_lot::RwLock<heal::Config>> = std::sync::LazyLock::new(|| parking_lot::RwLock::new(heal::Config::default()));
        /// Was `static globalAllHealState`.
        pub all_heal_state: LazyLock<Arc<allHealState>> = LazyLock::new(|| newHealState(GlobalContext.clone(), true));
        /// The always present healing routine ready to heal objects
        /// Was `static globalBackgroundHealRoutine`.
        pub background_heal_routine: LazyLock<Arc<healRoutine>> = LazyLock::new(|| Arc::new(newHealRoutine()));
        /// Was `static globalBackgroundHealState`.
        pub background_heal_state: LazyLock<Arc<allHealState>> = LazyLock::new(|| newHealState(GlobalContext.clone(), false));
        /// Was `static globalMRFState`.
        pub mrf_state: LazyLock<Arc<mrfState>> = LazyLock::new(|| Arc::new(newMRFState()));
        /// mrfPartialOpHook, when set, receives each partial operation in place of
        /// the queue, so that a test observes what is queued without racing the heal
        /// routines that consume it. Production never sets it.
        /// Was `static mrfPartialOpHook`.
        pub mrf_partial_op_hook: arc_swap::ArcSwapOption<Box<dyn Fn(PartialOperation) + Send + Sync>> = arc_swap::ArcSwapOption::const_empty();
    }
}
