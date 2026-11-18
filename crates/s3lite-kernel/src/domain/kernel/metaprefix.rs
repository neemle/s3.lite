//! The prefix of internal object metadata keys (compression, actual size, server-side encryption material, replication
//! and tiering state, inline-data flag, ...), a deployment setting like the system directory ([`super::sysdirs`]).
//!
//! Inside the process one logical prefix is used ([`LOGICAL_LOWER`] / [`LOGICAL_CANONICAL`], the constants of the object
//! layer). What is stored in `xl.meta` and what crosses the inter-node storage calls is the configured prefix of
//! [`MetaPrefix`]: [`DEFAULT_META_PREFIX`] for s3.lite, or the upstream spelling [`UPSTREAM_META_PREFIX`], set through
//! [`ENV_INTERNAL_META_PREFIX`], so that a volume written by the upstream server stays readable and writable. Reading
//! accepts both spellings in either letter case; writing emits the configured one, keeping the case style of the key
//! (`X-...-Internal-name` or `x-...-internal-name`). All nodes of a cluster must use the same value.
#![warn(unused_must_use)]
use std::borrow::Cow;

/// Environment variable that selects the prefix of internal metadata keys on disk and on the wire.
pub const ENV_INTERNAL_META_PREFIX: &str = "S3LITE_INTERNAL_META_PREFIX";

/// The prefix s3.lite writes by default (lower-case spelling).
pub(crate) const DEFAULT_META_PREFIX: &str = "x-s3lite-internal-";

/// The prefix of upstream volumes (lower-case spelling); set [`ENV_INTERNAL_META_PREFIX`] to it to stay compatible.
pub(crate) const UPSTREAM_META_PREFIX: &str = "x-minio-internal-";

/// The logical (in-process) prefix, lower-case spelling. Equal to [`DEFAULT_META_PREFIX`].
pub const LOGICAL_LOWER: &str = DEFAULT_META_PREFIX;

/// The logical (in-process) prefix in header-canonical spelling.
pub const LOGICAL_CANONICAL: &str = "X-S3lite-Internal-";

const UPSTREAM_CANONICAL: &str = "X-Minio-Internal-";

/// Why the prefix setting was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MetaPrefixError {
    #[error("{ENV_INTERNAL_META_PREFIX} {0:?} is not one of {DEFAULT_META_PREFIX:?} or {UPSTREAM_META_PREFIX:?}")]
    Unknown(String),
}

/// The configured prefix of internal metadata keys as stored and sent between nodes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MetaPrefix {
    /// [`DEFAULT_META_PREFIX`].
    #[default]
    S3lite,
    /// [`UPSTREAM_META_PREFIX`].
    Upstream,
}

/// The two spellings of one prefix.
struct Spelling {
    lower: &'static str,
    canonical: &'static str,
}

const S3LITE: Spelling = Spelling { lower: DEFAULT_META_PREFIX, canonical: LOGICAL_CANONICAL };
const UPSTREAM: Spelling = Spelling { lower: UPSTREAM_META_PREFIX, canonical: UPSTREAM_CANONICAL };

/// If `key` starts with a known prefix (either spelling, any letter case): whether it is the canonical spelling, and the
/// rest of the key behind the prefix.
fn split_known(key: &str) -> Option<(bool, &str)> {
    for sp in [&S3LITE, &UPSTREAM] {
        let n = sp.lower.len();
        if key.len() >= n && key.is_char_boundary(n) && key[..n].eq_ignore_ascii_case(sp.lower) {
            return Some((key[..n] == *sp.canonical, &key[n..]));
        }
    }
    None
}

/// Whether `key` carries an internal prefix of either spelling (a client must never be able to set such a key).
pub fn has_internal_prefix(key: &str) -> bool {
    split_known(key).is_some()
}

/// Like [`has_internal_prefix`], but the key must be longer than the prefix.
pub fn has_internal_prefix_longer(key: &str) -> bool {
    split_known(key).is_some_and(|(_, rest)| !rest.is_empty())
}

/// `key` in the logical spelling (what the process uses); keys without an internal prefix are returned as they are.
pub fn to_logical(key: &str) -> Cow<'_, str> {
    MetaPrefix::S3lite.to_stored(key)
}

impl MetaPrefix {
    /// Parses a value of [`ENV_INTERNAL_META_PREFIX`]: the full prefix, or the short names `s3lite` and `upstream`.
    pub fn parse(value: &str) -> Result<Self, MetaPrefixError> {
        let normalized = value.trim().to_ascii_lowercase();
        let normalized = normalized.trim_end_matches('-');
        for (prefix, short) in [(Self::S3lite, "s3lite"), (Self::Upstream, "upstream")] {
            if normalized == short || normalized == prefix.lower().trim_end_matches('-') {
                return Ok(prefix);
            }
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
        self.spelling().lower
    }

    /// The prefix in header-canonical spelling.
    pub fn canonical(self) -> &'static str {
        self.spelling().canonical
    }

    /// Whether this is the upstream spelling (a node with it is indistinguishable from an upstream node).
    pub fn is_upstream(self) -> bool {
        self == Self::Upstream
    }

    fn spelling(self) -> &'static Spelling {
        match self {
            Self::S3lite => &S3LITE,
            Self::Upstream => &UPSTREAM,
        }
    }

    /// `key` with its internal prefix (either spelling) replaced by this one, keeping the case style; keys without an
    /// internal prefix, and keys that already have it, are returned as they are.
    pub fn to_stored<'a>(self, key: &'a str) -> Cow<'a, str> {
        let Some((canonical, rest)) = split_known(key) else {
            return Cow::Borrowed(key);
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

    #[test]
    fn parse_accepts_the_two_spellings_and_short_names() {
        for value in ["x-s3lite-internal-", "X-S3LITE-INTERNAL-", " s3lite ", "x-s3lite-internal"] {
            assert_eq!(MetaPrefix::parse(value), Ok(MetaPrefix::S3lite), "{value:?}");
        }
        for value in ["x-minio-internal-", "X-Minio-Internal-", "upstream", "x-minio-internal"] {
            assert_eq!(MetaPrefix::parse(value), Ok(MetaPrefix::Upstream), "{value:?}");
        }
        for bad in ["", "x-other-internal-", "internal", "x-minio-", "x-s3lite-internal-x"] {
            assert!(MetaPrefix::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn lookup_reads_the_setting_once() {
        assert_eq!(MetaPrefix::from_lookup(|_| None), Ok(MetaPrefix::S3lite));
        assert_eq!(MetaPrefix::from_lookup(|_| Some("  ".into())), Ok(MetaPrefix::S3lite));
        let set = |k: &str| (k == ENV_INTERNAL_META_PREFIX).then(|| UPSTREAM_META_PREFIX.to_string());
        assert_eq!(MetaPrefix::from_lookup(set), Ok(MetaPrefix::Upstream));
        assert!(MetaPrefix::from_lookup(|_| Some("nope".into())).is_err());
    }

    #[test]
    fn keys_are_translated_keeping_the_case_style() {
        let up = MetaPrefix::Upstream;
        assert_eq!(up.to_stored("x-s3lite-internal-inline-data"), "x-minio-internal-inline-data");
        assert_eq!(up.to_stored("X-S3lite-Internal-compression"), "X-Minio-Internal-compression");
        assert_eq!(up.to_stored("x-minio-internal-crc"), "x-minio-internal-crc");
    }

    #[test]
    fn keys_are_translated_to_the_default_prefix_and_plain_keys_are_untouched() {
        let own = MetaPrefix::S3lite;
        assert_eq!(own.to_stored("X-Minio-Internal-actual-size"), "X-S3lite-Internal-actual-size");
        assert_eq!(own.to_stored("x-minio-internal-inline-data"), "x-s3lite-internal-inline-data");
        assert_eq!(own.to_stored("X-MINIO-INTERNAL-odd"), "x-s3lite-internal-odd");
        assert_eq!(own.to_stored("x-amz-meta-foo"), "x-amz-meta-foo");
    }

    #[test]
    fn untouched_keys_are_borrowed_not_copied() {
        let own = MetaPrefix::S3lite;
        assert!(matches!(own.to_stored("x-amz-meta-foo"), Cow::Borrowed(_)));
        assert!(matches!(own.to_stored("x-s3lite-internal-a"), Cow::Borrowed(_)));
        assert_eq!(to_logical("x-minio-internal-a"), "x-s3lite-internal-a");
        assert!(own.changes("x-minio-internal-a"));
        assert!(!own.changes("x-s3lite-internal-a"));
    }

    #[test]
    fn both_spellings_are_reserved() {
        for k in ["x-s3lite-internal-a", "X-S3lite-Internal-A", "x-minio-internal-a", "X-Minio-Internal-a", "X-MINIO-INTERNAL-"] {
            assert!(has_internal_prefix(k), "{k:?}");
        }
        assert!(!has_internal_prefix("x-amz-meta-x-minio-internal-a"));
        assert!(!has_internal_prefix("x-minio-int"));
    }

    #[test]
    fn the_longer_form_and_odd_input_are_handled() {
        assert!(has_internal_prefix_longer("x-minio-internal-a"));
        assert!(!has_internal_prefix_longer("x-minio-internal-"));
        assert!(!has_internal_prefix("\u{e9}x-minio-internal-a"));
        assert!(!has_internal_prefix("x-minio-internal\u{e9}"));
    }

    #[test]
    fn logical_spellings_match_the_default() {
        assert_eq!(LOGICAL_LOWER, MetaPrefix::S3lite.lower());
        assert_eq!(LOGICAL_CANONICAL, MetaPrefix::S3lite.canonical());
        assert_eq!(LOGICAL_CANONICAL.to_ascii_lowercase(), LOGICAL_LOWER);
        assert_eq!(UPSTREAM_CANONICAL.to_ascii_lowercase(), UPSTREAM_META_PREFIX);
    }
}
