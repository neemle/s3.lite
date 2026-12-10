#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::sync::LazyLock;
use std::path::Path;

/// The configuration directory below the home directory of the user that runs the server.
pub const DEFAULT_NATIVE_CONFIG_DIR: &str = ".silo";

// Directory contains below files/directories for HTTPS configuration.
pub const CERTS_DIR: &str = "certs";

// Directory contains all CA certificates other than system defaults for HTTPS.
pub const CERTS_CA_DIR: &str = "CAs";

// Public certificate file for HTTPS.
pub const PUBLIC_CERT_FILE: &str = "public.crt";

// Private key file for HTTPS.
pub const PRIVATE_KEY_FILE: &str = "private.key";

pub fn filepath_join(base: &str, name: &str) -> String {
    Path::new(base).join(name).to_string_lossy().to_string()
}

pub fn get_default_config_dir() -> String {
    // homedir.Dir()
    dirs::home_dir().map_or_else(String::new, |home| filepath_join(&home.to_string_lossy(), DEFAULT_NATIVE_CONFIG_DIR))
}

pub static DEFAULT_CONFIG_DIR_PATH: LazyLock<String> = LazyLock::new(get_default_config_dir);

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
