//! The process state of the server: one `AppState`, built once by the composition root (`s3lite-app`, leaked into a
//! `&'static`) and handed down to whoever reads it; there is no accessor.
//!
//! Step A of the AppState migration (spec "AppState design"): the `global*` statics of the reference port are fields
//! of the per-context structs below, with exactly the type and initial value they had, so every use site only
//! changed from `globalFoo` to `<ctx>.foo` of the state a function is given.
#![warn(unused_must_use)]

pub(crate) mod rt;
pub(crate) mod cfg;
pub(crate) mod host_cells;
pub mod iam;
pub(crate) mod iam_hub;
pub mod buckets;
pub mod notify;
pub(crate) mod repl;
pub mod ilm;
pub(crate) mod tiers;
pub mod batch;
pub mod scanner;
pub mod heal;
pub(crate) mod infra;
pub(crate) mod tele;
pub(crate) mod life;

#[cfg(test)]
mod runtime_ports_tests;

pub use rt::*;
pub use cfg::*;
pub use host_cells::*;
pub use iam::*;
pub use iam_hub::*;
pub use buckets::*;
pub use notify::*;
pub use repl::*;
pub use ilm::*;
pub use tiers::*;
pub use batch::*;
pub use scanner::*;
pub use heal::*;
pub use infra::*;
pub use tele::*;
pub use life::*;

pub struct AppState {
    /// The owner cells of the process facts and of the reloadable configuration (DOS-106): the composition root, the boot code,
    /// the config applier and the test beds write them; every other consumer reads them through the ports of `HostPorts`.
    pub cells: &'static HostCells,
    pub iam: IamState,
    pub buckets: BucketsState,
    pub notify: NotifyState,
    pub repl: ReplState,
    pub ilm: IlmState,
    pub tiers: TiersState,
    pub batch: BatchState,
    pub scanner: ScannerState,
    pub heal: HealState,
    pub infra: InfraState,
    pub tele: TeleState,
    pub life: LifeState,
}

impl AppState {
    /// A fresh state with every field at its initial value (the process uses one `static`, tests build their own).
    pub fn new() -> Self {
        Self::on(HostCells::leaked())
    }

    /// A state over the given owner cells (the composition root builds them first, so the code that writes them needs no state).
    pub fn on(cells: &'static HostCells) -> Self {
        AppState {
            cells,
            iam: IamState::new(),
            buckets: BucketsState::new(),
            notify: NotifyState::new(),
            repl: ReplState::new(),
            ilm: IlmState::new(),
            tiers: TiersState::new(),
            batch: BatchState::new(),
            scanner: ScannerState::new(),
            heal: HealState::new(),
            infra: InfraState::new(),
            tele: TeleState::new(),
            life: LifeState::new(),
        }
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

impl AppState {
    /// Builder of a partial state for tests: every context starts at its initial value, a test installs the fakes it needs.
    pub fn builder() -> AppStateBuilder {
        AppStateBuilder { state: AppState::new() }
    }
}

/// See [`AppState::builder`]. Services that a test does not install stay unset and answer `NotInitialized`.
pub struct AppStateBuilder {
    state: AppState,
}

impl AppStateBuilder {
    /// Run `f` on the state under construction (install a fake, set a flag).
    pub fn with(self, f: impl FnOnce(&AppState)) -> Self {
        f(&self.state);
        self
    }

    pub fn build(self) -> AppState {
        self.state
    }
}
