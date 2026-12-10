//! The prefix of internal object metadata keys (compression, actual size, server-side encryption material, replication
//! and tiering state, inline-data flag, ...), a deployment setting like the system directory ([`super::sysdirs`]).
//!
//! Inside the process and in the inter-node storage calls one logical prefix is used ([`LOGICAL_LOWER`] /
//! [`LOGICAL_CANONICAL`], the constants of the object layer). What is stored is the prefix of [`MetaPrefix`]: the one of the
//! vendor name the process runs with, so that a volume written by an older server goes on in its own format, unless
//! [`ENV_INTERNAL_META_PREFIX`] asks for [`DEFAULT_META_PREFIX`]. Reading accepts both spellings in either letter case;
//! writing emits the configured one, keeping the case style of the key (`X-...-Internal-name` or `x-...-internal-name`).
//! All nodes of a cluster must use the same value.
#![warn(unused_must_use)]
use super::vendor::{self, DEFAULT_VENDOR, ENV_VENDOR_COMPAT, Vendor};
use super::sysdirs::SysDirs;
use std::borrow::Cow;

/// Environment variable that selects the prefix of stored internal metadata keys.
pub const ENV_INTERNAL_META_PREFIX: &str = "S3LITE_INTERNAL_META_PREFIX";

/// The prefix of s3.lite itself (lower-case spelling).
pub(crate) const DEFAULT_META_PREFIX: &str = "x-s3lite-internal-";

/// The logical (in-process) prefix, lower-case spelling. Equal to [`DEFAULT_META_PREFIX`].
pub const LOGICAL_LOWER: &str = DEFAULT_META_PREFIX;

/// The logical (in-process) prefix in header-canonical spelling.
pub const LOGICAL_CANONICAL: &str = "X-S3lite-Internal-";

/// What stands between the vendor name and the rest of a key.
const MARK: &str = "-internal-";

/// Why the prefix setting was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MetaPrefixError {
    #[error("{ENV_INTERNAL_META_PREFIX} {0:?} is not {DEFAULT_META_PREFIX:?} nor the internal prefix of the {ENV_VENDOR_COMPAT} name this process runs with")]
    Unknown(String),
}

/// The two spellings of the internal prefix of one vendor name, and of the prefix of its user metadata keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spelling {
    lower: String,
    canonical: String,
    user_lower: String,
    user_canonical: String,
}

impl Spelling {
    /// The internal prefix behind the vendor prefix `x-<name>-` in its two spellings.
    pub(super) fn behind(header_prefix: &str, header_prefix_canonical: &str) -> Self {
        Self {
            lower: format!("{header_prefix}internal-"),
            canonical: format!("{header_prefix_canonical}Internal-"),
            user_lower: format!("{header_prefix}meta-"),
            user_canonical: format!("{header_prefix_canonical}Meta-"),
        }
    }
}

/// The configured prefix of stored internal metadata keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetaPrefix {
    /// [`DEFAULT_META_PREFIX`].
    S3lite,
    /// The prefix of the vendor name of an older server (see [`MetaPrefix::upstream_of`]), for the internal keys and the user keys.
    Upstream(&'static Spelling),
    /// The two namespaces differ (see [`MetaPrefix::on_volume`]): the internal keys follow the setting, the user keys the volume.
    /// None is the spelling of the product.
    Split { internal: Option<&'static Spelling>, user: Option<&'static Spelling> },
}

impl Default for MetaPrefix {
    /// What is written when [`ENV_INTERNAL_META_PREFIX`] is not set: the prefix of the active vendor name.
    fn default() -> Self {
        Self::of(vendor::active())
    }
}

/// `key` split at an internal prefix `x-<name>-internal-` of any vendor name, in any letter case: the name, whether the prefix
/// is in header-canonical spelling, and the rest of the key.
fn split_internal(key: &str) -> Option<(&str, bool, &str)> {
    let (lead, body) = key.split_at_checked(2)?;
    let (name, tail) = body.split_at(body.find('-')?);
    let (mark, rest) = tail.split_at_checked(MARK.len())?;
    let named = !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphanumeric());
    if !named || !lead.eq_ignore_ascii_case("x-") || !mark.eq_ignore_ascii_case(MARK) {
        return None;
    }
    let mut letters = name.bytes();
    let capitalised = letters.next().is_some_and(|first| !first.is_ascii_lowercase()) && letters.all(|byte| !byte.is_ascii_uppercase());
    Some((name, lead == "X-" && capitalised && mark == "-Internal-", rest))
}

/// If `key` carries an internal prefix that a server of `vendor` understands: whether it is the canonical spelling, and the
/// rest of the key behind the prefix. A compatibility profile understands its own prefix and the s3.lite one. The default
/// profile understands the prefix of every name: it holds no name of an older server, and metadata stored under one must
/// never be taken for metadata of a client.
fn split_known<'k>(vendor: &Vendor, key: &'k str) -> Option<(bool, &'k str)> {
    let (name, canonical, rest) = split_internal(key)?;
    let known = vendor.is_default() || name.eq_ignore_ascii_case(DEFAULT_VENDOR) || name.eq_ignore_ascii_case(vendor.name());
    known.then_some((canonical, rest))
}

/// Whether `key` carries an internal prefix of either spelling (a client must never be able to set such a key).
pub fn has_internal_prefix(key: &str) -> bool {
    split_known(vendor::active(), key).is_some()
}

/// Like [`has_internal_prefix`], but the key must be longer than the prefix.
pub fn has_internal_prefix_longer(key: &str) -> bool {
    split_known(vendor::active(), key).is_some_and(|(_, rest)| !rest.is_empty())
}

/// `key` in the logical spelling (what the process uses); keys without an internal prefix are returned as they are.
pub fn to_logical(key: &str) -> Cow<'_, str> {
    MetaPrefix::S3lite.to_stored(key)
}

impl MetaPrefix {
    /// [`Self::upstream_of`] for a profile that lives as long as the process, without a copy of its spelling.
    fn of(vendor: &'static Vendor) -> Self {
        if vendor.is_default() { Self::S3lite } else { Self::Upstream(vendor.internal_spelling()) }
    }

    /// The prefix of `vendor`; the s3.lite one for the default profile.
    pub fn upstream_of(vendor: &Vendor) -> Self {
        if vendor.is_default() {
            return Self::S3lite;
        }
        // read once at boot: the spelling lives as long as the process
        Self::Upstream(Box::leak(Box::new(vendor.internal_spelling().clone())))
    }

    /// Parses a value of [`ENV_INTERNAL_META_PREFIX`]: the full prefix, or the short names `s3lite` and `upstream`.
    pub fn parse(value: &str) -> Result<Self, MetaPrefixError> {
        Self::parse_for(vendor::active(), value)
    }

    /// [`Self::parse`] for a server of `vendor`: the default profile has no prefix besides its own.
    pub fn parse_for(vendor: &Vendor, value: &str) -> Result<Self, MetaPrefixError> {
        let normalized = value.trim().to_ascii_lowercase();
        let normalized = normalized.trim_end_matches('-');
        if normalized == DEFAULT_VENDOR || normalized == DEFAULT_META_PREFIX.trim_end_matches('-') {
            return Ok(Self::S3lite);
        }
        if !vendor.is_default() && (normalized == "upstream" || normalized == format!("{}internal", vendor.header_prefix())) {
            return Ok(Self::upstream_of(vendor));
        }
        Err(MetaPrefixError::Unknown(value.to_string()))
    }

    /// Reads the setting from `lookup` (the process environment at boot; a blank value means "not set").
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, MetaPrefixError> {
        lookup(ENV_INTERNAL_META_PREFIX)
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .map_or_else(|| Ok(Self::default()), |value| Self::parse(&value))
    }

    /// The spelling of the internal keys (none: the product's).
    fn internal_of(self) -> Option<&'static Spelling> {
        match self {
            Self::S3lite => None,
            Self::Upstream(spelling) => Some(spelling),
            Self::Split { internal, .. } => internal,
        }
    }

    /// The spelling of the user keys (none: the product's).
    pub(super) fn user_of(self) -> Option<&'static Spelling> {
        match self {
            Self::S3lite => None,
            Self::Upstream(spelling) => Some(spelling),
            Self::Split { user, .. } => user,
        }
    }

    /// The prefix in lower-case spelling.
    pub fn lower(self) -> &'static str {
        self.internal_of().map_or(DEFAULT_META_PREFIX, |spelling| &spelling.lower)
    }

    /// The prefix in header-canonical spelling.
    pub fn canonical(self) -> &'static str {
        self.internal_of().map_or(LOGICAL_CANONICAL, |spelling| &spelling.canonical)
    }

    /// Whether the internal keys are in the upstream spelling (a node with it is indistinguishable from an upstream node).
    pub fn is_upstream(self) -> bool {
        self.internal_of().is_some()
    }

    /// This prefix for the volume `sys` of a server that runs with the active profile: the user metadata keys are in the
    /// spelling of the vendor name the volume belongs to (`.<name>.sys`), whatever `S3LITE_INTERNAL_META_PREFIX` asks for the
    /// internal keys, and in the product's own spelling on its native volume, where a profile has fallen back to it. A volume
    /// of any other name (a custom `.<name>.sys`) is of no vendor: the user keys stay as they are.
    pub fn on_volume(self, sys: &SysDirs) -> Self {
        self.on_volume_of(sys, vendor::active())
    }

    /// [`Self::on_volume`] for the profile `vendor` of the process.
    fn on_volume_of(self, sys: &SysDirs, vendor: &'static Vendor) -> Self {
        let user = if sys.reserves(DEFAULT_VENDOR) {
            None
        } else if !vendor.is_default() && sys.reserves(vendor.name()) {
            Some(vendor.internal_spelling())
        } else {
            return self;
        };
        match (self.internal_of(), user) {
            (None, None) => Self::S3lite,
            (Some(internal), Some(user)) if internal == user => Self::Upstream(user),
            (internal, user) => Self::Split { internal, user },
        }
    }

    /// The prefix `key` takes under this one, and the rest of the key behind it; none for a key that stays as it is. Borrows
    /// everything: nothing is built to tell.
    fn rewrite<'k>(self, vendor: &Vendor, key: &'k str) -> Option<(&'static str, &'k str)> {
        let Some((canonical, rest)) = split_known(vendor, key) else {
            return self.rewrite_user(vendor, key);
        };
        let prefix = if canonical { self.canonical() } else { self.lower() };
        (!key.starts_with(prefix)).then_some((prefix, rest))
    }

    /// `key` with its internal prefix (either spelling) replaced by this one, keeping the case style; keys without an
    /// internal prefix, and keys that already have it, are returned as they are. The prefix of user metadata keys follows
    /// the same way (see [`Self::on_volume`]): a key the client set as `x-s3lite-meta-*` is stored as `x-<vendor>-meta-*`
    /// where the stored names are the vendor's, and is read back as `x-s3lite-meta-*`.
    pub fn to_stored<'a>(self, key: &'a str) -> Cow<'a, str> {
        self.to_stored_in(vendor::active(), key)
    }

    /// [`Self::to_stored`] for a server that runs with `vendor`.
    pub fn to_stored_in<'a>(self, vendor: &Vendor, key: &'a str) -> Cow<'a, str> {
        match self.rewrite(vendor, key) {
            Some((prefix, rest)) => Cow::Owned(format!("{prefix}{rest}")),
            None => Cow::Borrowed(key),
        }
    }

    /// Whether [`Self::to_stored`] would change `key`. Builds nothing.
    pub fn changes(self, key: &str) -> bool {
        self.changes_in(vendor::active(), key)
    }

    /// [`Self::changes`] for a server that runs with `vendor`.
    pub fn changes_in(self, vendor: &Vendor, key: &str) -> bool {
        self.rewrite(vendor, key).is_some()
    }
}

mod user;
#[cfg(test)]
mod tests;
