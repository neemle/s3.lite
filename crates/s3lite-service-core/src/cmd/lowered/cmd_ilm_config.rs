//! Items lowered out of `cmd/ilm_config` so that the crates form a DAG (services split, phase A).

use parking_lot::RwLock as PLRwLock;
use s3lite_config::internal::config::ilm;

// NOTE: Go keeps `mu sync.RWMutex` next to `cfg`; here cfg is additionally wrapped for interior mutability.
pub(crate) struct IlmConfig {
    pub mu: PLRwLock<()>,
    pub cfg: PLRwLock<ilm::Config>,
}

impl IlmConfig {
    pub(crate) fn get_expiration_workers(&self) -> i64 {
        let _g = self.mu.read();

        self.cfg.read().expiration_workers as i64
    }

    pub(crate) fn get_transition_workers(&self) -> i64 {
        let _g = self.mu.read();

        self.cfg.read().transition_workers as i64
    }

    pub fn update(&self, cfg: ilm::Config) {
        let _g = self.mu.write();

        *self.cfg.write() = cfg;
    }
}
