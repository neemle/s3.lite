//! PORT OF go-src/cmd/config-dir.go (134 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::sync::LazyLock;
use parking_lot::RwLock as PLRwLock;
use std::path::Path;
use std::path::PathBuf;

// New installations use the s3.lite-branded directory. The legacy directory is
// still selected when it is the only existing choice.
pub const defaultNativeConfigDir: &str = ".silo";
pub const legacyConfigDir: &str = ".minio";

// Directory contains below files/directories for HTTPS configuration.
pub const certsDir: &str = "certs";

// Directory contains all CA certificates other than system defaults for HTTPS.
pub const certsCADir: &str = "CAs";

// Public certificate file for HTTPS.
pub const publicCertFile: &str = "public.crt";

// Private key file for HTTPS.
pub const privateKeyFile: &str = "private.key";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum defaultConfigDirState {
    defaultConfigDirNew = 0,
    defaultConfigDirLegacy = 1,
    defaultConfigDirAmbiguous = 2,
}
pub use defaultConfigDirState::{defaultConfigDirAmbiguous, defaultConfigDirLegacy, defaultConfigDirNew};

/// ConfigDir - points to a user set directory.
#[derive(Clone, Default, Debug)]
pub struct ConfigDir {
    pub path: String,
}

pub(crate) fn filepath_Join(a: &str, b: &str) -> String {
    Path::new(a).join(b).to_string_lossy().to_string()
}

pub fn selectDefaultConfigDir(homeDir: &str) -> (String, defaultConfigDirState) {
    let nativeDir = filepath_Join(homeDir, defaultNativeConfigDir);
    let legacyDir = filepath_Join(homeDir, legacyConfigDir);
    let nativeErr = std::fs::metadata(&nativeDir);
    let srvErr = std::fs::metadata(&legacyDir);

    // os.IsNotExist(err)
    let isNotExist = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
    let nativeExists = nativeErr.is_ok() || !isNotExist(nativeErr.as_ref().err().unwrap());
    let legacyExists = srvErr.is_ok() || !isNotExist(srvErr.as_ref().err().unwrap());
    if nativeExists && legacyExists {
        (nativeDir, defaultConfigDirAmbiguous)
    } else if nativeExists {
        (nativeDir, defaultConfigDirNew)
    } else if legacyExists {
        (legacyDir, defaultConfigDirLegacy)
    } else {
        (nativeDir, defaultConfigDirNew)
    }
}

pub fn getDefaultConfigDir() -> (String, defaultConfigDirState) {
    // homedir.Dir()
    let homeDir = match dirs::home_dir() {
        Some(h) => h.to_string_lossy().to_string(),
        None => return (String::new(), defaultConfigDirNew),
    };

    selectDefaultConfigDir(&homeDir)
}

// var ( defaultConfigDirPath, defaultConfigDirSelection = getDefaultConfigDir() )
static defaultConfigDirPathAndSelection: LazyLock<(String, defaultConfigDirState)> = LazyLock::new(|| getDefaultConfigDir());
pub static defaultConfigDirPath: LazyLock<String> = LazyLock::new(|| defaultConfigDirPathAndSelection.0.clone());
pub static defaultConfigDirSelection: LazyLock<defaultConfigDirState> = LazyLock::new(|| defaultConfigDirPathAndSelection.1);



impl ConfigDir {
    /// Get - returns current directory.
    pub fn Get(&self) -> String {
        self.path.clone()
    }
}

/// Attempts to create all directories, ignores any permission denied errors.
pub fn mkdirAllIgnorePerm(path: &str) -> Result<()> {
    // os.MkdirAll(path, 0o700)
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    let mut err: Result<()> = b.create(path).map_err(|e| e.into());
    if let Err(e) = &err {
        // It is possible in kubernetes like deployments this directory
        // is already mounted and is not writable, ignore any write errors.
        if osIsPermission(e) {
            err = Ok(());
        }
    }
    err
}

pub fn getConfigFile(rt: &RuntimeState) -> String {
    filepath_Join(&rt.config_dir.read().Get(), sysConfigFile)
}

pub fn getPublicCertFile(rt: &RuntimeState) -> String {
    filepath_Join(&rt.certs_dir.read().Get(), publicCertFile)
}

pub fn getPrivateKeyFile(rt: &RuntimeState) -> String {
    filepath_Join(&rt.certs_dir.read().Get(), privateKeyFile)
}
