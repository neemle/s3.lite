//! The process state of the server: one `AppState`, built once in a `static`, reached through [`app()`].
//!
//! Step A of the AppState migration (spec "AppState design"): the `global*` statics of the Go port are fields of the
//! per-context structs below, with exactly the type and initial value they had, so every use site only changed from
//! `globalFoo` to `app().<ctx>.foo`. Steps B and C turn the accessor into explicit parameters and delete it.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

mod tiers;
mod tele;
mod life;

pub use tiers::*;
pub use tele::*;
pub use life::*;

pub struct AppState {
    pub tiers: TiersState,
    pub tele: TeleState,
    pub life: LifeState,
}

impl AppState {
    /// A fresh state with every field at its initial value (the process uses one `static`, tests build their own).
    pub const fn new() -> Self {
        AppState {
            tiers: TiersState::new(),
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

static APP: AppState = AppState::new();

/// The process-wide state: a constant address, no lock, no reference count (hot paths call it freely).
#[inline(always)]
pub fn app() -> &'static AppState {
    &APP
}
