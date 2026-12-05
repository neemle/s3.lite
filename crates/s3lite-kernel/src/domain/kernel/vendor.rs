//! The vendor name of a deployment and every identifier derived from it.
//!
//! This is the single place that knows which vendor name the server runs under. The name is a runtime setting, not a
//! constant: the environment variable [`ENV_VENDOR_COMPAT`] selects it (default [`DEFAULT_VENDOR`]), and every
//! vendor-flavoured identifier is built from it here, so that the rest of the code holds no literal of any vendor name.
//! Starting with the vendor name of an older server whose data and clients must keep working reproduces that server's
//! identifiers byte for byte; with the default the identifiers carry the s3.lite name.
//!
//! The name is `[a-z0-9]+`, so the derived identifiers need no escaping in a path, a header name or a variable name.
//! All nodes of one cluster must run with the same name, and a drive written under one name is refused under another
//! (see [`super::sysdirs::foreign_sys_dir`]).
//!
//! Two ways to use a profile:
//! * pure code takes a `&Vendor` (or a value derived from it, like [`super::sysdirs::SysDirs`]) as an explicit argument, so
//!   one test can run the same code under two profiles without any process-global state;
//! * code that cannot carry a value reads the process-global profile with [`active`], which [`install`] sets once at boot
//!   (and which is the default profile until then).
#![warn(unused_must_use)]
use std::borrow::Cow;
use std::sync::OnceLock;

/// Environment variable that selects the vendor name.
pub const ENV_VENDOR_COMPAT: &str = "VENDOR_COMPAT";

/// The vendor name of s3.lite itself.
pub const DEFAULT_VENDOR: &str = "s3lite";

const MAX_LEN: usize = 32;

/// Why a vendor name was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VendorError {
    #[error("{ENV_VENDOR_COMPAT} is empty")]
    Empty,
    #[error("{ENV_VENDOR_COMPAT} {0:?} is longer than {MAX_LEN} bytes")]
    TooLong(String),
    #[error("{ENV_VENDOR_COMPAT} {0:?} must consist of lower-case ASCII letters and digits only ([a-z0-9]+)")]
    BadCharacters(String),
    #[error("{ENV_VENDOR_COMPAT} {requested:?} cannot be applied: this process already runs with {active:?} (the vendor name is set once, before anything uses it)")]
    AlreadyInstalled { active: String, requested: String },
}

/// A validated vendor name with the identifiers derived from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vendor {
    name: Cow<'static, str>,
}

impl Default for Vendor {
    fn default() -> Self {
        Self { name: Cow::Borrowed(DEFAULT_VENDOR) }
    }
}

impl Vendor {
    /// Validates `name`: not empty, at most 32 bytes, lower-case ASCII letters and digits only.
    pub fn new(name: &str) -> Result<Self, VendorError> {
        if name.is_empty() {
            return Err(VendorError::Empty);
        }
        if name.len() > MAX_LEN {
            return Err(VendorError::TooLong(name.to_string()));
        }
        if !name.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit()) {
            return Err(VendorError::BadCharacters(name.to_string()));
        }
        Ok(Self { name: Cow::Owned(name.to_string()) })
    }

    /// Reads [`ENV_VENDOR_COMPAT`] from `lookup` (the process environment at boot; a blank or missing value means the
    /// default profile).
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, VendorError> {
        lookup(ENV_VENDOR_COMPAT)
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .map_or_else(|| Ok(Self::default()), |value| Self::new(&value))
    }

    /// The name itself, e.g. `s3lite`: the root of the reserved API paths.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The name in upper case, e.g. `S3LITE`: the prefix of the environment variables.
    pub fn upper(&self) -> String {
        self.name.to_ascii_uppercase()
    }

    /// The name with a leading capital, e.g. `S3lite`: the part of the codes that start with `X`.
    pub fn title(&self) -> String {
        let (first, rest) = self.name.split_at(1);
        format!("{}{rest}", first.to_ascii_uppercase())
    }

    /// The system volume at the root of every drive, e.g. `.s3lite.sys`.
    pub fn sys_volume(&self) -> String {
        format!(".{}.sys", self.name)
    }

    /// The root bucket name that is reserved for the server's own paths, e.g. `s3lite` (no user bucket may take it).
    pub fn reserved_root(&self) -> &str {
        &self.name
    }

    /// Whether this is the default s3.lite profile.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

static DEFAULT_PROFILE: Vendor = Vendor { name: Cow::Borrowed(DEFAULT_VENDOR) };
static INSTALLED: OnceLock<Vendor> = OnceLock::new();

/// The process-global profile: the one [`install`] set, else the default profile.
pub fn active() -> &'static Vendor {
    INSTALLED.get().unwrap_or(&DEFAULT_PROFILE)
}

/// Sets the process-global profile once, at boot, before anything reads [`active`]. Installing the profile that is already
/// active succeeds; any other profile is refused, because identifiers derived from two names would mix in one process.
pub fn install(vendor: Vendor) -> Result<&'static Vendor, VendorError> {
    INSTALLED.set(vendor.clone()).ok();
    let current = active();
    if *current == vendor {
        return Ok(current);
    }
    Err(VendorError::AlreadyInstalled { active: current.name().to_string(), requested: vendor.name().to_string() })
}
