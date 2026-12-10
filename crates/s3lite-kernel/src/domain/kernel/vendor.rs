//! The vendor name of a deployment and the names of stored data derived from it.
//!
//! The environment variable [`ENV_VENDOR_COMPAT`] selects the name (default [`DEFAULT_VENDOR`]). It affects only what is kept on
//! a volume or in other stored form: the system volume, the keys of stored object metadata, the section names of stored
//! formats, the ARNs inside stored configuration and the queue directories. Starting with the vendor name of an older server
//! serves the volumes that server wrote. What a client or a peer node sees on the wire (headers, paths, error codes, metric
//! names, JSON keys, the default credential) and the names of environment variables are the product's own under every name.
//!
//! The name is `[a-z0-9]+`, so the derived names need no escaping. All nodes of one cluster must run with the same name. A drive
//! that holds the system volume of another name is refused (see [`super::sysdirs::foreign_sys_dir`]), except that another name
//! than the default takes up a volume of the default name when the drives hold none of its own (see
//! [`super::sysdirs::sys_dirs_of_drives`]).
//!
//! Two ways to use a profile:
//! * pure code takes a `&Vendor` (or a value derived from it, like [`super::sysdirs::SysDirs`]) as an explicit argument, so
//!   one test can run the same code under two profiles without any process-global state;
//! * code that cannot carry a value reads the process-global profile with [`active`], which [`install`] sets once, at start. A
//!   name that is fixed per source line is a [`super::vendor_ident::Ident`], which resolves against the global profile on first
//!   use and keeps the result.
//!
//! The first [`active`] without an install settles the process on the default profile: names derived from it may already be
//! kept, so [`install`] refuses any other profile afterwards.
#![warn(unused_must_use)]
use super::metaprefix::Spelling;
use std::sync::OnceLock;

/// Environment variable that selects the vendor name.
pub const ENV_VENDOR_COMPAT: &str = "VENDOR_COMPAT";

/// The vendor name of s3.lite itself.
pub const DEFAULT_VENDOR: &str = "s3lite";

const MAX_LEN: usize = 32;

/// The services of the ARNs a vendor issues under its own name (a resource of S3 itself is always of `aws`).
const VENDOR_ARN_SERVICES: [&str; 6] = ["sqs", "replication", "kms", "iam", "lambda", "s3-object-lambda"];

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

/// A validated vendor name with the prefixes derived from it. The prefixes are built once with the value, so the accessors hand
/// out borrows (`&'static str` when the value is the process-global profile) and never format on a hot path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vendor {
    name: String,
    header_prefix: String,
    header_prefix_canonical: String,
    arn_prefix: String,
    internal_spelling: Spelling,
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
        let (header_prefix, header_prefix_canonical) = (format!("x-{name}-"), format!("X-{title}-"));
        Self {
            name: name.to_string(),
            internal_spelling: Spelling::behind(&header_prefix, &header_prefix_canonical),
            header_prefix,
            header_prefix_canonical,
            arn_prefix: format!("arn:{name}:"),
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

    /// The name itself, e.g. `s3lite`: the ARN partition and the first part of stored names.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The name with a leading capital, e.g. `S3lite`.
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

    /// The prefix of the vendor's own stored metadata keys in lower case, e.g. `x-s3lite-`.
    pub fn header_prefix(&self) -> &str {
        &self.header_prefix
    }

    /// The same prefix in header-canonical spelling, e.g. `X-S3lite-`.
    pub fn header_prefix_canonical(&self) -> &str {
        &self.header_prefix_canonical
    }

    /// The prefix of stored internal metadata keys, e.g. `x-s3lite-internal-` (see [`super::metaprefix`]).
    pub(super) fn internal_spelling(&self) -> &Spelling {
        &self.internal_spelling
    }

    /// The prefix of the vendor's own ARNs, e.g. `arn:s3lite:` (the partition field is [`Self::name`]).
    pub fn arn_prefix(&self) -> &str {
        &self.arn_prefix
    }

    /// What to add to the error of a refused ARN: when this is the default profile and the ARN of a vendor service (not a
    /// mistyped S3 resource) names another vendor as its partition, the setting that reads such ARNs (stored configuration of a server of that name meets this); else nothing.
    /// The name comes from the ARN, so no vendor is known here.
    pub fn arn_hint(&self, arn: &str) -> String {
        let partition = arn
            .strip_prefix("arn:")
            .and_then(|rest| rest.split_once(':'))
            .filter(|(_, rest)| rest.split_once(':').is_some_and(|(service, _)| VENDOR_ARN_SERVICES.contains(&service)))
            .and_then(|(partition, _)| Self::new(partition).ok());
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

/// Sets the process-global profile once, at boot, before anything reads [`active`]. Installing the profile that is already
/// active succeeds; any other profile is refused, also one that comes after a read of the default profile, because names
/// derived from two vendor names would mix in one process.
pub fn install(vendor: Vendor) -> Result<&'static Vendor, VendorError> {
    INSTALLED.set(vendor.clone()).ok();
    let current = active();
    if *current == vendor {
        return Ok(current);
    }
    Err(VendorError::AlreadyInstalled { active: current.name().to_string(), requested: vendor.name().to_string() })
}
