//! The worker counts of the lifecycle subsystem as the process holds them (the config applier updates them, the lifecycle workers read them).
use super::Config;
use parking_lot::RwLock as PLRwLock;

// NOTE: the reference keeps `mu sync.RWMutex` next to `cfg`; here cfg is additionally wrapped for interior
// mutability.
pub struct IlmConfig {
    pub mu: PLRwLock<()>,
    pub cfg: PLRwLock<Config>,
}

impl IlmConfig {
    pub fn get_expiration_workers(&self) -> i64 {
        let _g = self.mu.read();

        self.cfg.read().expiration_workers as i64
    }

    pub fn get_transition_workers(&self) -> i64 {
        let _g = self.mu.read();

        self.cfg.read().transition_workers as i64
    }

    pub fn update(&self, cfg: Config) {
        let _g = self.mu.write();

        *self.cfg.write() = cfg;
    }
}
