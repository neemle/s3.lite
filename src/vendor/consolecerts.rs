//! vendor shim `consolecerts` (owner: G4) -- stand-in for github.com/minio/console/pkg/certs.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use parking_lot::RwLock;

/// ConfigDir - points to a user set directory.
#[derive(Debug, Clone, Default)]
pub struct ConfigDir {
    pub Path: String,
}

impl ConfigDir {
    /// Get - returns current directory.
    pub fn Get(&self) -> String {
        self.Path.clone()
    }

    /// Set - saves the directory path.
    pub fn Set(&mut self, dir: &str) {
        self.Path = dir.to_string();
    }
}

/// GlobalCertsDir - points to the certs directory.
pub static GlobalCertsDir: RwLock<Option<ConfigDir>> = RwLock::new(None);

/// GlobalCertsCADir - points to the CA certs directory.
pub static GlobalCertsCADir: RwLock<Option<ConfigDir>> = RwLock::new(None);

const certsDir: &str = "certs";
const certsCADir: &str = "CAs";

/// GetCertsDirPath - get the certs directory (the one set via GlobalCertsDir).
pub fn GetCertsDirPath() -> Result<String> {
    match GlobalCertsDir.read().as_ref() {
        Some(d) => Ok(d.Get()),
        None => Err(anyhow!("certs directory is not set")),
    }
}

/// GetCertsCADirPath - get the CA certs directory.
pub fn GetCertsCADirPath() -> Result<String> {
    match GlobalCertsCADir.read().as_ref() {
        Some(d) => Ok(d.Get()),
        None => Err(anyhow!("certs CA directory is not set")),
    }
}
