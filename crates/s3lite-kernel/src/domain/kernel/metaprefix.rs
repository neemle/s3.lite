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

/// The prefix of user metadata keys in the product's own names (lower case, header-canonical): what a client sends and gets.
const USER_META_LOGICAL: (&str, &str) = ("x-s3lite-meta-", "X-S3lite-Meta-");

/// The configured prefix of stored internal metadata keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetaPrefix {
    /// [`DEFAULT_META_PREFIX`].
    S3lite,
    /// The prefix of the vendor name of an older server (see [`MetaPrefix::upstream_of`]).
    Upstream(&'static Spelling),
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

/// `key` split at a user metadata prefix `x-<name>-meta-` of any vendor name but `amz`, in any letter case: the name, whether the
/// prefix is in header-canonical spelling, and the rest of the key.
fn split_user(key: &str) -> Option<(&str, bool, &str)> {
    const MARK: &str = "-meta-";
    let (lead, body) = key.split_at_checked(2)?;
    let (name, tail) = body.split_at(body.find('-')?);
    let (mark, rest) = tail.split_at_checked(MARK.len())?;
    let named = !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphanumeric()) && !name.eq_ignore_ascii_case("amz");
    if !named || !lead.eq_ignore_ascii_case("x-") || !mark.eq_ignore_ascii_case(MARK) {
        return None;
    }
    Some((name, lead == "X-", rest))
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

    /// The prefix in lower-case spelling.
    pub fn lower(self) -> &'static str {
        match self {
            Self::S3lite => DEFAULT_META_PREFIX,
            Self::Upstream(spelling) => &spelling.lower,
        }
    }

    /// The prefix in header-canonical spelling.
    pub fn canonical(self) -> &'static str {
        match self {
            Self::S3lite => LOGICAL_CANONICAL,
            Self::Upstream(spelling) => &spelling.canonical,
        }
    }

    /// Whether this is the upstream spelling (a node with it is indistinguishable from an upstream node).
    pub fn is_upstream(self) -> bool {
        matches!(self, Self::Upstream(_))
    }

    /// The prefix of user metadata keys in the lower-case and the header-canonical spelling.
    fn user_prefixes(self) -> (&'static str, &'static str) {
        match self {
            Self::S3lite => USER_META_LOGICAL,
            Self::Upstream(spelling) => (&spelling.user_lower, &spelling.user_canonical),
        }
    }

    /// `key` with its user metadata prefix replaced by this one, keeping the case style; any other key is returned as it is. A
    /// key a client can set is `x-amz-meta-*` (never changed) or `x-s3lite-meta-*`; what a vendor's server stored besides
    /// the first is `x-<name>-meta-*` (any name, since that is only in stored data), which reads back as `x-s3lite-meta-*`.
    fn to_stored_user<'a>(self, key: &'a str) -> Cow<'a, str> {
        let Some((name, canonical, rest)) = split_user(key) else {
            return Cow::Borrowed(key);
        };
        if !matches!(self, Self::S3lite) && !name.eq_ignore_ascii_case(DEFAULT_VENDOR) {
            return Cow::Borrowed(key);
        }
        let (lower, upper) = self.user_prefixes();
        let prefix = if canonical { upper } else { lower };
        if key.starts_with(prefix) {
            return Cow::Borrowed(key);
        }
        Cow::Owned(format!("{prefix}{rest}"))
    }

    /// `key` with its internal prefix (either spelling) replaced by this one, keeping the case style; keys without an
    /// internal prefix, and keys that already have it, are returned as they are. The prefix of user metadata keys follows the
    /// same way: a key the client set as `x-s3lite-meta-*` is stored as `x-<vendor>-meta-*` where the stored names are the
    /// vendor's, and is read back as `x-s3lite-meta-*`.
    pub fn to_stored<'a>(self, key: &'a str) -> Cow<'a, str> {
        let Some((canonical, rest)) = split_known(vendor::active(), key) else {
            return self.to_stored_user(key);
        };
        let prefix = if canonical { self.canonical() } else { self.lower() };
        if key.starts_with(prefix) {
            return Cow::Borrowed(key);
        }
        Cow::Owned(format!("{prefix}{rest}"))
    }

    /// Whether [`Self::to_stored`] would change `key`.
    pub fn changes(self, key: &str) -> bool {
        matches!(self.to_stored(key), Cow::Owned(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::kernel::vendor_tests::compat_fixture;

    /// The compatibility profile and `rest` in the two spellings of its internal prefix (lower, canonical).
    fn upstream(rest: &str) -> (Vendor, String, String) {
        let (compat, _) = compat_fixture();
        let lower = format!("{}internal-{rest}", compat.header_prefix());
        let canonical = format!("{}Internal-{rest}", compat.header_prefix_canonical());
        (compat, lower, canonical)
    }

    #[test]
    fn parse_accepts_the_two_spellings_and_short_names() {
        let (compat, lower, canonical) = upstream("");
        for value in ["x-s3lite-internal-", "X-S3LITE-INTERNAL-", " s3lite ", "x-s3lite-internal"] {
            assert_eq!(MetaPrefix::parse(value), Ok(MetaPrefix::S3lite), "{value:?}");
            assert_eq!(MetaPrefix::parse_for(&compat, value), Ok(MetaPrefix::S3lite), "{value:?}");
        }
        for value in [lower.as_str(), canonical.as_str(), "upstream", lower.trim_end_matches('-')] {
            assert_eq!(MetaPrefix::parse_for(&compat, value), Ok(MetaPrefix::upstream_of(&compat)), "{value:?}");
            assert!(MetaPrefix::parse(value).is_err(), "{value:?} needs the compatibility profile");
        }
        for bad in ["", "x-other-internal-", "internal", compat.header_prefix(), "x-s3lite-internal-x"] {
            assert!(MetaPrefix::parse(bad).is_err(), "{bad:?}");
            assert!(MetaPrefix::parse_for(&compat, bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn lookup_reads_the_setting_once() {
        assert_eq!(MetaPrefix::from_lookup(|_| None), Ok(MetaPrefix::S3lite));
        assert_eq!(MetaPrefix::from_lookup(|_| Some("  ".into())), Ok(MetaPrefix::S3lite));
        let set = |k: &str| (k == ENV_INTERNAL_META_PREFIX).then(|| DEFAULT_META_PREFIX.to_string());
        assert_eq!(MetaPrefix::from_lookup(set), Ok(MetaPrefix::S3lite));
        assert!(MetaPrefix::from_lookup(|_| Some("nope".into())).is_err());
    }

    #[test]
    fn the_upstream_prefix_is_the_one_of_the_vendor() {
        let (compat, lower, canonical) = upstream("");
        let prefix = MetaPrefix::upstream_of(&compat);
        assert_eq!((prefix.lower(), prefix.canonical(), prefix.is_upstream()), (lower.as_str(), canonical.as_str(), true));
        assert_eq!(MetaPrefix::upstream_of(&Vendor::default()), MetaPrefix::S3lite);
        let own = MetaPrefix::S3lite;
        assert_eq!((own.lower(), own.canonical(), own.is_upstream()), (DEFAULT_META_PREFIX, LOGICAL_CANONICAL, false));
    }

    #[test]
    fn an_unset_prefix_is_the_one_of_the_profile() {
        let compat: &'static Vendor = Box::leak(Box::new(compat_fixture().0));
        assert_eq!(MetaPrefix::of(compat), MetaPrefix::upstream_of(compat));
        assert_eq!(MetaPrefix::default(), MetaPrefix::S3lite, "the tests run with the default profile");
    }

    #[test]
    fn keys_are_translated_keeping_the_case_style() {
        let (compat, lower, canonical) = upstream("crc");
        let up = MetaPrefix::upstream_of(&compat);
        assert_eq!(up.to_stored("x-s3lite-internal-crc"), lower);
        assert_eq!(up.to_stored("X-S3lite-Internal-crc"), canonical);
        assert_eq!(up.to_stored(&lower), lower);
    }

    #[test]
    fn the_default_profile_reads_the_prefix_of_every_name_and_leaves_plain_keys() {
        let own = MetaPrefix::S3lite;
        let (_, lower, canonical) = upstream("actual-size");
        assert_eq!(own.to_stored(&canonical), "X-S3lite-Internal-actual-size");
        assert_eq!(own.to_stored(&lower), "x-s3lite-internal-actual-size");
        assert_eq!(own.to_stored(&lower.to_ascii_uppercase()), "x-s3lite-internal-ACTUAL-SIZE");
        assert_eq!(own.to_stored("x-amz-meta-foo"), "x-amz-meta-foo");
        for odd in ["X-OTHER-Internal-a", "x-Other-Internal-a", "X-other-Internal-a", "X-Other-internal-a"] {
            assert_eq!(to_logical(odd), "x-s3lite-internal-a", "{odd} is not canonical");
        }
        assert_eq!(to_logical("X-9ther-Internal-a"), "X-S3lite-Internal-a");
    }

    #[test]
    fn a_compatibility_profile_understands_its_own_prefix_and_the_s3lite_one_only() {
        let (compat, lower, canonical) = upstream("a");
        assert_eq!(split_known(&compat, &lower), Some((false, "a")));
        assert_eq!(split_known(&compat, &canonical), Some((true, "a")));
        assert_eq!(split_known(&compat, "X-S3lite-Internal-a"), Some((true, "a")));
        assert_eq!(split_known(&compat, "x-other-internal-a"), None);
        assert_eq!(split_known(&Vendor::default(), "x-other-internal-a"), Some((false, "a")));
    }

    #[test]
    fn untouched_keys_are_borrowed_not_copied() {
        let own = MetaPrefix::S3lite;
        let (_, lower, _) = upstream("a");
        assert!(matches!(own.to_stored("x-amz-meta-foo"), Cow::Borrowed(_)));
        assert!(matches!(own.to_stored("x-s3lite-internal-a"), Cow::Borrowed(_)));
        assert_eq!(to_logical(&lower), "x-s3lite-internal-a");
        assert!(own.changes(&lower));
        assert!(!own.changes("x-s3lite-internal-a"));
    }

    #[test]
    fn both_spellings_are_reserved() {
        let (_, lower, canonical) = upstream("a");
        for k in ["x-s3lite-internal-a", "X-S3lite-Internal-A", lower.as_str(), canonical.as_str(), &lower.to_ascii_uppercase()] {
            assert!(has_internal_prefix(k), "{k}");
            assert!(has_internal_prefix_longer(k), "{k}");
        }
        assert!(has_internal_prefix("x-s3lite-internal-"));
        assert!(!has_internal_prefix_longer("x-s3lite-internal-"));
        for plain in ["x-amz-meta-x-s3lite-internal-a", "x-s3lite-int", "x-s3lite-internal\u{e9}", "\u{e9}x-s3lite-internal-a", "\u{e9}", "x", "x-", "x--internal-a", "x-a b-internal-c", "y-s3lite-internal-a", "x-s3lite"] {
            assert!(!has_internal_prefix(plain), "{plain}");
        }
    }

    #[test]
    fn user_metadata_keys_follow_the_profile_in_both_directions_keeping_the_case_style() {
        let (compat, _, _) = upstream("a");
        let stored = MetaPrefix::upstream_of(&compat);
        let (lower, canonical) = (format!("{}meta-", compat.header_prefix()), format!("{}Meta-", compat.header_prefix_canonical()));

        assert_eq!(stored.to_stored("x-s3lite-meta-City"), format!("{lower}City"));
        assert_eq!(stored.to_stored("X-S3lite-Meta-City"), format!("{canonical}City"));
        assert_eq!(MetaPrefix::S3lite.to_stored(&format!("{lower}City")), "x-s3lite-meta-City");
        assert_eq!(MetaPrefix::S3lite.to_stored(&format!("{canonical}City")), "X-S3lite-Meta-City");
        assert!(stored.changes("x-s3lite-meta-a"));
        assert!(!stored.changes(&format!("{lower}a")));
        assert!(!MetaPrefix::S3lite.changes("x-s3lite-meta-a"));
        // what is not user metadata of the product or of a vendor name is left alone
        for plain in ["x-amz-meta-a", "X-Amz-Meta-a", "x-s3lite-met", "x-s3lite-meta", "\u{e9}", "x", "x-", "x--meta-a", "x-a b-meta-c", "y-s3lite-meta-a", "content-type", "x-s3lite-other-a", "x-s3lite-metaa-a", "x\u{e9}", "x-\u{e9}-meta-a", "x-a\u{e9}-meta-a", "x-s3lite-meta"] {
            assert!(matches!(stored.to_stored(plain), Cow::Borrowed(_)), "{plain}");
            assert!(matches!(MetaPrefix::S3lite.to_stored(plain), Cow::Borrowed(_)), "{plain}");
        }
        // the spelling of another vendor name is not rewritten into the spelling of this one
        // the letter case of the prefix is free; the style of the key decides the spelling written
        assert_eq!(stored.to_stored("x-S3LITE-META-a"), format!("{lower}a"));
        assert_eq!(stored.to_stored("X-S3LITE-META-a"), format!("{canonical}a"));
        assert_eq!(stored.to_stored("X-s3lite-meta-a"), format!("{canonical}a"));
        assert!(matches!(stored.to_stored("x-other-meta-a"), Cow::Borrowed(_)));
        assert_eq!(MetaPrefix::S3lite.to_stored("x-other-meta-a"), "x-s3lite-meta-a");
    }

    #[test]
    fn logical_spellings_match_the_default() {
        assert_eq!(LOGICAL_LOWER, MetaPrefix::S3lite.lower());
        assert_eq!(LOGICAL_CANONICAL, MetaPrefix::S3lite.canonical());
        assert_eq!(LOGICAL_CANONICAL.to_ascii_lowercase(), LOGICAL_LOWER);
    }
}
