//! The process state of the server: one `AppState`, built once in a `static`, reached through [`app()`].
//!
//! Step A of the AppState migration (spec "AppState design"): the `global*` statics of the Go port are fields of the
//! per-context structs below, with exactly the type and initial value they had, so every use site only changed from
//! `globalFoo` to `app().<ctx>.foo`. Steps B and C turn the accessor into explicit parameters and delete it.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

mod rt;
mod cfg;
mod iam;
mod buckets;
mod notify;
mod repl;
mod ilm;
mod tiers;
mod batch;
mod scanner;
mod heal;
mod infra;
mod tele;
mod life;

pub use rt::*;
pub use cfg::*;
pub use iam::*;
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
    pub rt: RuntimeState,
    pub cfg: ConfigState,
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
    pub const fn new() -> Self {
        AppState {
            rt: RuntimeState::new(),
            cfg: ConfigState::new(),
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

static APP: AppState = AppState::new();

/// The process-wide state: a constant address, no lock, no reference count (hot paths call it freely).
#[inline(always)]
pub fn app() -> &'static AppState {
    &APP
}
