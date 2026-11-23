//! Process-state context `heal`: Heal state, background heal routine, MRF.
#![warn(unused_must_use)]
use crate::cmd::heal_types::{BackgroundHealView, PartialOperation};
use s3lite_host_ports::hub_any::HubAny;
use s3lite_kernel::domain::kernel::dynamic_timeouts::{DynamicTimeout, new_dynamic_timeout};
use s3lite_state::Svc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::sync::Arc;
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
        pub all_heal_state: Svc<dyn HubAny> = Svc::new();
        /// The always present healing routine ready to heal objects
        /// Was `static globalBackgroundHealRoutine`.
        pub background_heal_routine: Svc<dyn HubAny> = Svc::new();
        /// Was `static globalBackgroundHealState`.
        pub background_heal_state: Svc<dyn HubAny> = Svc::new();
        /// Was `static globalMRFState`.
        pub mrf_state: Svc<dyn HubAny> = Svc::new();
        /// What the metrics read of the background heal sequence (installed with the heal services).
        pub background_view: Svc<dyn BackgroundHealView> = Svc::new();
        /// mrfPartialOpHook, when set, receives each partial operation in place of
        /// the queue, so that a test observes what is queued without racing the heal
        /// routines that consume it. Production never sets it.
        /// Was `static mrfPartialOpHook`.
        pub mrf_partial_op_hook: arc_swap::ArcSwapOption<Box<dyn Fn(PartialOperation) + Send + Sync>> = arc_swap::ArcSwapOption::const_empty();
    }
}
