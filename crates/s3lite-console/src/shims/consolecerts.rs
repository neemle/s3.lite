//! vendor shim `consolecerts` (owner: G4) -- stand-in for console/pkg/certs.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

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
