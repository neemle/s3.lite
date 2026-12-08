//! The vendor name of a deployment and every identifier derived from it.
//!
//! This is the single place that knows which vendor name the server runs under. The name is a runtime setting, not a
//! constant: the environment variable [`ENV_VENDOR_COMPAT`] selects it (default [`DEFAULT_VENDOR`]), and every
//! vendor-flavoured identifier is built from it here, so that the rest of the code holds no literal of any vendor name.
//! Starting with the vendor name of an older server whose data and clients must keep working reproduces that server's
//! identifiers byte for byte; with the default the identifiers carry the s3.lite name.
//!
//! The name is `[a-z0-9]+`, so the derived identifiers need no escaping in a path, a header name or a variable name.
//! All nodes of one cluster must run with the same name. A drive that holds the system volume of another name is refused (see
//! [`super::sysdirs::foreign_sys_dir`]), except that another name than the default takes up a volume of the default name when
//! the drives hold none of its own (see [`super::sysdirs::sys_dirs_of_drives`]).
//!
//! Two ways to use a profile:
//! * pure code takes a `&Vendor` (or a value derived from it, like [`super::sysdirs::SysDirs`]) as an explicit argument, so
//!   one test can run the same code under two profiles without any process-global state;
//! * code that cannot carry a value reads the process-global profile with [`active`], which [`install`] sets once, as the first
//!   thing the process does. A name that is fixed per source line (a header, an error code) is an
//!   [`super::vendor_ident::Ident`], which resolves against the global profile on first use and keeps the result.
//!
//! The first [`active`] without an install settles the process on the default profile: names derived from it may already be
//! kept, so [`install`] refuses any other profile afterwards. Code that runs to find the vendor name must not call [`active`]
//! (see [`crate::pkg::env::get_value_before_vendor`]).
#![warn(unused_must_use)]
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

/// A validated vendor name with the identifiers derived from it. The derived prefixes are built once with the value, so the
/// accessors hand out borrows (`&'static str` when the value is the process-global profile) and never format on a hot path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vendor {
    name: String,
    header_prefix: String,
    header_prefix_canonical: String,
    error_prefix: String,
    arn_prefix: String,
    env_prefix: String,
    default_credential: String,
}

impl Default for Vendor {
    fn default() -> Self {
        Self::build(DEFAULT_VENDOR)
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
        Ok(Self::build(name))
    }

    /// The value for a name that is already validated.
    fn build(name: &str) -> Self {
        let (first, rest) = name.split_at(1);
        let title = format!("{}{rest}", first.to_ascii_uppercase());
        Self {
            name: name.to_string(),
            header_prefix: format!("x-{name}-"),
            header_prefix_canonical: format!("X-{title}-"),
            error_prefix: format!("X{title}"),
            arn_prefix: format!("arn:{name}:"),
            env_prefix: format!("{}_", name.to_ascii_uppercase()),
            default_credential: format!("{name}admin"),
        }
    }

    /// Reads [`ENV_VENDOR_COMPAT`] from `lookup` (the process environment at boot; a blank or missing value means the
    /// default profile).
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, VendorError> {
        lookup(ENV_VENDOR_COMPAT)
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .map_or_else(|| Ok(Self::default()), |value| Self::new(&value))
    }

    /// The name itself, e.g. `s3lite`: the root of the reserved API paths and the ARN partition.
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

    /// The name in the spelling of a brand: [`Self::title`], with a trailing `io` initialism in capitals. It is the spelling of
    /// the few identifiers that are case-sensitive and write the initialism that way.
    pub fn brand(&self) -> String {
        let title = self.title();
        match title.strip_suffix("io").filter(|stem| !stem.is_empty()) {
            Some(stem) => format!("{stem}IO"),
            None => title,
        }
    }

    /// The system volume at the root of every drive, e.g. `.s3lite.sys`.
    pub fn sys_volume(&self) -> String {
        format!(".{}.sys", self.name)
    }

    /// The prefix of the vendor's own HTTP headers and metadata keys in lower case, e.g. `x-s3lite-`.
    pub fn header_prefix(&self) -> &str {
        &self.header_prefix
    }

    /// The same prefix in header-canonical spelling, e.g. `X-S3lite-`.
    pub fn header_prefix_canonical(&self) -> &str {
        &self.header_prefix_canonical
    }

    /// The prefix of the vendor's own error codes, e.g. `XS3lite` (a code is this prefix and a name: `XS3liteBackendDown`).
    pub fn error_prefix(&self) -> &str {
        &self.error_prefix
    }

    /// The prefix of the vendor's own ARNs, e.g. `arn:s3lite:` (the partition field is [`Self::name`]).
    pub fn arn_prefix(&self) -> &str {
        &self.arn_prefix
    }

    /// The prefix of the vendor's environment variables, e.g. `S3LITE_`.
    pub fn env_prefix(&self) -> &str {
        &self.env_prefix
    }

    /// The default root credential (the access key and the secret key are the same word), e.g. `s3liteadmin`.
    pub fn default_credential(&self) -> &str {
        &self.default_credential
    }

    /// The root bucket name that is reserved for the server's own paths, e.g. `s3lite` (no user bucket may take it).
    pub fn reserved_root(&self) -> &str {
        &self.name
    }

    /// What to add to the error of a refused ARN: when this is the default profile and the ARN names another vendor as its
    /// partition, the setting that reads such ARNs (stored configuration of a server of that name meets this); else nothing.
    /// The name comes from the ARN, so no vendor is known here.
    pub fn arn_hint(&self, arn: &str) -> String {
        let partition = arn.strip_prefix("arn:").and_then(|rest| rest.split_once(':')).and_then(|(partition, _)| Self::new(partition).ok());
        match partition {
            Some(other) if self.is_default() && !other.is_default() && other.name() != "aws" => {
                format!(" (an ARN of the vendor name {name:?}: data stored by a server of that name is read with {ENV_VENDOR_COMPAT}={name})", name = other.name())
            }
            _ => String::new(),
        }
    }

    /// Whether this is the default s3.lite profile.
    pub fn is_default(&self) -> bool {
        self.name == DEFAULT_VENDOR
    }
}

static INSTALLED: OnceLock<Vendor> = OnceLock::new();

/// The process-global profile: the one [`install`] set, else the default profile, which the process keeps from then on.
pub fn active() -> &'static Vendor {
    INSTALLED.get_or_init(Vendor::default)
}

/// The profile [`install`] or an earlier [`active`] settled, `None` while the process has none: for code that runs to find the
/// vendor name and must not settle it.
pub(crate) fn installed() -> Option<&'static Vendor> {
    INSTALLED.get()
}

/// Sets the process-global profile once, at boot, before anything reads [`active`]. Installing the profile that is already
/// active succeeds; any other profile is refused, also one that comes after a read of the default profile, because identifiers
/// derived from two names would mix in one process.
pub fn install(vendor: Vendor) -> Result<&'static Vendor, VendorError> {
    INSTALLED.set(vendor.clone()).ok();
    let current = active();
    if *current == vendor {
        return Ok(current);
    }
    Err(VendorError::AlreadyInstalled { active: current.name().to_string(), requested: vendor.name().to_string() })
}
