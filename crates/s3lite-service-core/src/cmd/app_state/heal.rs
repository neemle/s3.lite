//! AppState context `heal`: Heal state, background heal routine, MRF.
#![warn(unused_must_use)]
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use super::super::*;
use crate::prelude::*;
use std::sync::LazyLock;
use crate::internal::config::heal;
use std::time::Duration;

s3lite_state::state_struct! {
    /// Heal state, background heal routine, MRF.
    pub struct HealState {
        /// Was `static newDiskHealingTimeout`.
        pub new_disk_healing_timeout: LazyLock<Arc<DynamicTimeout>> = LazyLock::new(|| new_dynamic_timeout(Duration::from_secs(30), Duration::from_secs(10)));
        /// globalHealConfig heal.Config
        /// Was `static globalHealConfig`.
        pub heal_config: std::sync::LazyLock<parking_lot::RwLock<heal::Config>> = std::sync::LazyLock::new(|| parking_lot::RwLock::new(heal::Config::default()));
        /// Was `static globalAllHealState`.
        pub all_heal_state: LazyLock<Arc<AllHealState>> = LazyLock::new(|| new_heal_state(GLOBAL_CONTEXT.clone(), true));
        /// The always present healing routine ready to heal objects
        /// Was `static globalBackgroundHealRoutine`.
        pub background_heal_routine: LazyLock<Arc<HealRoutine>> = LazyLock::new(|| Arc::new(new_heal_routine()));
        /// Was `static globalBackgroundHealState`.
        pub background_heal_state: LazyLock<Arc<AllHealState>> = LazyLock::new(|| new_heal_state(GLOBAL_CONTEXT.clone(), false));
        /// Was `static globalMRFState`.
        pub mrf_state: LazyLock<Arc<MrfState>> = LazyLock::new(|| Arc::new(new_mrf_state()));
        /// mrfPartialOpHook, when set, receives each partial operation in place of
        /// the queue, so that a test observes what is queued without racing the heal
        /// routines that consume it. Production never sets it.
        /// Was `static mrfPartialOpHook`.
        pub mrf_partial_op_hook: arc_swap::ArcSwapOption<Box<dyn Fn(PartialOperation) + Send + Sync>> = arc_swap::ArcSwapOption::const_empty();
    }
}
