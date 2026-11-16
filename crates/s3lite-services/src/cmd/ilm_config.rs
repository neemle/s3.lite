//! PORT OF go-src/cmd/ilm-config.go (57 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use once_cell::sync::Lazy;
use parking_lot::RwLock as PLRwLock;

use crate::internal::config::ilm;


// NOTE: Go keeps `mu sync.RWMutex` next to `cfg`; here cfg is additionally wrapped for interior mutability.
pub struct ilmConfig {
    pub mu: PLRwLock<()>,
    pub cfg: PLRwLock<ilm::Config>,
}

impl ilmConfig {
    pub fn getExpirationWorkers(&self) -> i64 {
        let _g = self.mu.read();

        self.cfg.read().ExpirationWorkers as i64
    }

    pub fn getTransitionWorkers(&self) -> i64 {
        let _g = self.mu.read();

        self.cfg.read().TransitionWorkers as i64
    }

    pub fn update(&self, cfg: ilm::Config) {
        let _g = self.mu.write();

        *self.cfg.write() = cfg;
    }
}
