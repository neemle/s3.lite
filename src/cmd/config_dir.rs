//! PORT OF go-src/cmd/config-dir.go (134 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use once_cell::sync::Lazy;
use parking_lot::RwLock as PLRwLock;
use std::path::Path;
use std::path::PathBuf;

// New installations use the s3.lite-branded directory. The legacy directory is
// still selected when it is the only existing choice.
pub const defaultSiloConfigDir: &str = ".silo";
pub const legacyMinioConfigDir: &str = ".minio";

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

fn filepath_Join(a: &str, b: &str) -> String {
    Path::new(a).join(b).to_string_lossy().to_string()
}

pub fn selectDefaultConfigDir(homeDir: &str) -> (String, defaultConfigDirState) {
    let siloDir = filepath_Join(homeDir, defaultSiloConfigDir);
    let minioDir = filepath_Join(homeDir, legacyMinioConfigDir);
    let siloErr = std::fs::metadata(&siloDir);
    let minioErr = std::fs::metadata(&minioDir);

    // os.IsNotExist(err)
    let isNotExist = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
    let siloExists = siloErr.is_ok() || !isNotExist(siloErr.as_ref().err().unwrap());
    let minioExists = minioErr.is_ok() || !isNotExist(minioErr.as_ref().err().unwrap());
    if siloExists && minioExists {
        (siloDir, defaultConfigDirAmbiguous)
    } else if siloExists {
        (siloDir, defaultConfigDirNew)
    } else if minioExists {
        (minioDir, defaultConfigDirLegacy)
    } else {
        (siloDir, defaultConfigDirNew)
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
static defaultConfigDirPathAndSelection: Lazy<(String, defaultConfigDirState)> = Lazy::new(|| getDefaultConfigDir());
pub static defaultConfigDirPath: Lazy<String> = Lazy::new(|| defaultConfigDirPathAndSelection.0.clone());
pub static defaultConfigDirSelection: Lazy<defaultConfigDirState> = Lazy::new(|| defaultConfigDirPathAndSelection.1);
pub static defaultConfigDirWarningOnce: std::sync::Once = std::sync::Once::new();

// Default config, certs and CA directories.
pub static defaultConfigDir: Lazy<Arc<ConfigDir>> = Lazy::new(|| Arc::new(ConfigDir { path: defaultConfigDirPath.clone() }));
pub static defaultCertsDir: Lazy<Arc<ConfigDir>> = Lazy::new(|| Arc::new(ConfigDir { path: filepath_Join(&defaultConfigDirPath, certsDir) }));
pub static defaultCertsCADir: Lazy<Arc<ConfigDir>> = Lazy::new(|| Arc::new(ConfigDir { path: filepath_Join(&filepath_Join(&defaultConfigDirPath, certsDir), certsCADir) }));

// Points to current configuration directory -- deprecated, to be removed in future.
pub static globalConfigDir: Lazy<PLRwLock<Arc<ConfigDir>>> = Lazy::new(|| PLRwLock::new(defaultConfigDir.clone()));
// Points to current certs directory set by user with --certs-dir
pub static globalCertsDir: Lazy<PLRwLock<Arc<ConfigDir>>> = Lazy::new(|| PLRwLock::new(defaultCertsDir.clone()));
// Points to relative path to certs directory and is <value-of-certs-dir>/CAs
pub static globalCertsCADir: Lazy<PLRwLock<Arc<ConfigDir>>> = Lazy::new(|| PLRwLock::new(defaultCertsCADir.clone()));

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
    #[cfg(unix)]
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

pub fn getConfigFile() -> String {
    filepath_Join(&globalConfigDir.read().Get(), minioConfigFile)
}

pub fn getPublicCertFile() -> String {
    filepath_Join(&globalCertsDir.read().Get(), publicCertFile)
}

pub fn getPrivateKeyFile() -> String {
    filepath_Join(&globalCertsDir.read().Get(), privateKeyFile)
}
