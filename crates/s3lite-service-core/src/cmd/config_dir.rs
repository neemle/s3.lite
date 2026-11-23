//! PORT OF go-src/cmd/config-dir.go (134 lines)
#![warn(unused_must_use)]
use anyhow::Result;
use crate::cmd::runtime;
use crate::cmd::app_state::{AppState, cfg};
use crate::cmd::hub_ports::{LifecycleSysHandle, ReplicationStatsReports};
use s3lite_bucket_types::bucket_meta_ports::{
    BucketEncryptionQueries, BucketMetadataStore, BucketObjectLockQueries, BucketPolicyQueries,
    BucketQuotaQueries, BucketVersioningQueries,
};
use s3lite_host_ports::access::ConfigDirectories;
use s3lite_host_ports::config_dir::ConfigDir;
use s3lite_host_ports::host::HostPorts;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_types::cmd::os_is_permission;
use s3lite_types::reloc::misc::SYS_CONFIG_FILE;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::sync::LazyLock;
use std::path::Path;

// New installations use the s3.lite-branded directory. The legacy directory is
// still selected when it is the only existing choice.
pub const DEFAULT_NATIVE_CONFIG_DIR: &str = ".silo";
pub const LEGACY_CONFIG_DIR: &str = ".minio";

// Directory contains below files/directories for HTTPS configuration.
pub const CERTS_DIR: &str = "certs";

// Directory contains all CA certificates other than system defaults for HTTPS.
pub const CERTS_CA_DIR: &str = "CAs";

// Public certificate file for HTTPS.
pub const PUBLIC_CERT_FILE: &str = "public.crt";

// Private key file for HTTPS.
pub const PRIVATE_KEY_FILE: &str = "private.key";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum DefaultConfigDirState {
    DefaultConfigDirNew = 0,
    DefaultConfigDirLegacy = 1,
    DefaultConfigDirAmbiguous = 2,
}
pub use DefaultConfigDirState::{DefaultConfigDirAmbiguous, DefaultConfigDirLegacy, DefaultConfigDirNew};

pub fn filepath_join(base: &str, name: &str) -> String {
    Path::new(base).join(name).to_string_lossy().to_string()
}

pub fn select_default_config_dir(home_dir: &str) -> (String, DefaultConfigDirState) {
    let native_dir = filepath_join(home_dir, DEFAULT_NATIVE_CONFIG_DIR);
    let legacy_dir = filepath_join(home_dir, LEGACY_CONFIG_DIR);
    let native_err = std::fs::metadata(&native_dir);
    let srv_err = std::fs::metadata(&legacy_dir);

    // os.IsNotExist(err)
    let is_not_exist = |error: &std::io::Error| error.kind() == std::io::ErrorKind::NotFound;
    let native_exists = native_err.is_ok() || !is_not_exist(native_err.as_ref().err().unwrap());
    let legacy_exists = srv_err.is_ok() || !is_not_exist(srv_err.as_ref().err().unwrap());
    if native_exists && legacy_exists {
        (native_dir, DefaultConfigDirAmbiguous)
    } else if native_exists {
        (native_dir, DefaultConfigDirNew)
    } else if legacy_exists {
        (legacy_dir, DefaultConfigDirLegacy)
    } else {
        (native_dir, DefaultConfigDirNew)
    }
}

pub fn get_default_config_dir() -> (String, DefaultConfigDirState) {
    // homedir.Dir()
    dirs::home_dir().map_or((String::new(), DefaultConfigDirNew), |home| select_default_config_dir(&home.to_string_lossy()))
}

// var ( defaultConfigDirPath, defaultConfigDirSelection = getDefaultConfigDir() )
static DEFAULT_CONFIG_DIR_PATH_AND_SELECTION: LazyLock<(String, DefaultConfigDirState)> = LazyLock::new(get_default_config_dir);
pub static DEFAULT_CONFIG_DIR_PATH: LazyLock<String> = LazyLock::new(|| DEFAULT_CONFIG_DIR_PATH_AND_SELECTION.0.clone());



/// Attempts to create all directories, ignores any permission denied errors.
pub fn mkdir_all_ignore_perm(path: &str) -> Result<()> {
    // os.MkdirAll(path, 0o700)
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    let mut error: Result<()> = builder.create(path).map_err(std::convert::Into::into);
    if let Err(creation_error) = &error {
        // It is possible in kubernetes like deployments this directory
        // is already mounted and is not writable, ignore any write errors.
        if os_is_permission(creation_error) {
            error = Ok(());
        }
    }
    error
}

pub fn get_config_file(runtime: HostPorts<'_>) -> String {
    filepath_join(&runtime.dirs.config_dir().get_value(), SYS_CONFIG_FILE)
}

pub fn get_public_cert_file(runtime: HostPorts<'_>) -> String {
    filepath_join(&runtime.dirs.certs_dir().get_value(), PUBLIC_CERT_FILE)
}

pub fn get_private_key_file(runtime: HostPorts<'_>) -> String {
    filepath_join(&runtime.dirs.certs_dir().get_value(), PRIVATE_KEY_FILE)
}

#[cfg(test)]
mod tests;
