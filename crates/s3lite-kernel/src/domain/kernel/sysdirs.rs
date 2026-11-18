//! The name of the system directory of a drive (the volume that holds `format.json`, `config/`, `buckets/`,
//! `multipart/`, `tmp/`) and every name derived from it.
//!
//! The name is a deployment setting, not a constant: s3.lite defaults to [`DEFAULT_SYS_DIR`] and the environment
//! variable [`ENV_SYS_DIR`] overrides it, so that setting it to [`LEGACY_SYS_DIR`] opens a volume created by the upstream
//! server this product descends from. The value is read once at boot, validated by [`SysDirs::new`], and carried as an explicit value by the object
//! layer, the drives and the format code. The name travels in inter-node storage REST calls as the volume name, so all
//! nodes of one cluster must use the same value.
#![warn(unused_must_use)]
use std::sync::Arc;

/// Environment variable that overrides the system directory name.
pub const ENV_SYS_DIR: &str = "S3LITE_SYS_DIR";

/// The system directory name of a new s3.lite volume.
pub(crate) const DEFAULT_SYS_DIR: &str = ".s3lite.sys";

/// The system directory name of upstream volumes (set [`ENV_SYS_DIR`] to it to open such a volume).
pub const LEGACY_SYS_DIR: &str = ".minio.sys";

const MAX_LEN: usize = 64;

/// Why a system directory name was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SysDirError {
    #[error("{ENV_SYS_DIR} is empty")]
    Empty,
    #[error("{ENV_SYS_DIR} {0:?} is longer than {MAX_LEN} bytes")]
    TooLong(String),
    #[error("{ENV_SYS_DIR} {0:?} must start with '.' so that it can never be a bucket name")]
    NotHidden(String),
    #[error("{ENV_SYS_DIR} {0:?} is not a single path component of letters, digits, '.', '_' and '-'")]
    BadComponent(String),
}

#[derive(Debug, PartialEq, Eq)]
struct Names {
    meta: String,
    multipart: String,
    tmp: String,
    trash: String,
    config: String,
    buckets: String,
}

/// The validated system directory name with the volume names derived from it. Cloning shares one allocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SysDirs(Arc<Names>);

fn plain_component(name: &str) -> bool {
    let chars_ok = name.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'));
    chars_ok && name != "." && name != ".." && !name.ends_with('.')
}

impl SysDirs {
    /// Validates `name`: one path component, not empty, at most 64 bytes, starting with '.' (so it cannot be a bucket
    /// name, which also keeps it clear of the reserved root bucket), no separators and no spaces.
    pub fn new(name: &str) -> Result<Self, SysDirError> {
        if name.is_empty() {
            return Err(SysDirError::Empty);
        }
        if name.len() > MAX_LEN {
            return Err(SysDirError::TooLong(name.to_string()));
        }
        if !name.starts_with('.') {
            return Err(SysDirError::NotHidden(name.to_string()));
        }
        if !plain_component(name) {
            return Err(SysDirError::BadComponent(name.to_string()));
        }
        Ok(Self(Arc::new(Names {
            meta: name.to_string(),
            multipart: format!("{name}/multipart"),
            tmp: format!("{name}/tmp"),
            trash: format!("{name}/tmp/.trash"),
            config: format!("{name}/config"),
            buckets: format!("{name}/buckets"),
        })))
    }

    /// The system directory of s3.lite itself ([`DEFAULT_SYS_DIR`]).
    pub fn standard() -> Self {
        Self::new(DEFAULT_SYS_DIR).expect("the default system directory name is valid")
    }

    /// Reads the override from `lookup` (the process environment at boot; a blank value means "not set").
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, SysDirError> {
        lookup(ENV_SYS_DIR)
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .map_or_else(|| Ok(Self::standard()), |value| Self::new(&value))
    }

    /// The system directory (volume) name, e.g. `.s3lite.sys`.
    pub fn meta(&self) -> &str {
        &self.0.meta
    }

    /// The multipart volume (`<sys>/multipart`).
    pub fn multipart(&self) -> &str {
        &self.0.multipart
    }

    /// The temporary volume (`<sys>/tmp`).
    pub fn tmp(&self) -> &str {
        &self.0.tmp
    }

    /// The trash volume of deleted data (`<sys>/tmp/.trash`).
    pub fn trash(&self) -> &str {
        &self.0.trash
    }

    /// The configuration volume (`<sys>/config`).
    pub fn config(&self) -> &str {
        &self.0.config
    }

    /// The bucket metadata and data usage volume (`<sys>/buckets`).
    pub fn buckets(&self) -> &str {
        &self.0.buckets
    }

    /// Whether `bucket` is the system directory or a volume below it.
    pub fn is_meta_bucket(&self, bucket: &str) -> bool {
        bucket.starts_with(self.meta())
    }
}

/// The system directory names a volume of this product family can carry.
const KNOWN_NAMES: [&str; 2] = [DEFAULT_SYS_DIR, LEGACY_SYS_DIR];

/// A drive that holds the `format.json` of a volume under another known system directory name than `sys` and none
/// under `sys` itself: the volume was created with a different `S3LITE_SYS_DIR` and must not be formatted anew.
/// Returns that other name. The check only reads (it never creates, moves or deletes anything).
pub fn foreign_format(drive_root: &std::path::Path, sys_dirs: &SysDirs) -> Option<&'static str> {
    let has = |name: &str| drive_root.join(name).join("format.json").is_file();
    if has(sys_dirs.meta()) {
        return None;
    }
    KNOWN_NAMES.iter().copied().find(|n| *n != sys_dirs.meta() && has(n))
}

/// The refusal text for [`foreign_format`]: what was found, what the server is set to, and what to do.
pub fn foreign_format_message(drive_root: &std::path::Path, found: &str, sys_dirs: &SysDirs) -> String {
    format!(
        "drive {} holds a volume formatted under {found:?}, but this server uses the system directory {:?};          set {ENV_SYS_DIR}={found} to open that volume (all nodes of a cluster need the same value);          nothing was changed on the drive",
        drive_root.display(),
        sys_dirs.meta()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::kernel::objnames::SYS_RESERVED_BUCKET;

    #[test]
    fn default_and_derived_names() {
        let dirs = SysDirs::standard();
        let derived = [
            (dirs.meta(), ".s3lite.sys"),
            (dirs.multipart(), ".s3lite.sys/multipart"),
            (dirs.tmp(), ".s3lite.sys/tmp"),
            (dirs.trash(), ".s3lite.sys/tmp/.trash"),
            (dirs.config(), ".s3lite.sys/config"),
            (dirs.buckets(), ".s3lite.sys/buckets"),
        ];
        for (actual, expected) in derived {
            assert_eq!(actual, expected);
        }
        for (name, expected) in [(".s3lite.sys", true), (".s3lite.sys/tmp", true), ("photos", false), (".minio.sys", false)] {
            assert_eq!(dirs.is_meta_bucket(name), expected, "{name}");
        }
    }

    #[test]
    fn legacy_name_derives_the_legacy_layout() {
        let dirs = SysDirs::new(LEGACY_SYS_DIR).unwrap();
        assert_eq!(dirs.trash(), ".minio.sys/tmp/.trash");
        assert_eq!(dirs.buckets(), ".minio.sys/buckets");
    }

    #[test]
    fn invalid_names_are_refused() {
        assert_eq!(SysDirs::new(""), Err(SysDirError::Empty));
        for bad in ["sys", SYS_RESERVED_BUCKET, "..", ".", ".a/b", ".a\\b", ".a b", ".a.", "./x", ".\u{e9}"] {
            assert!(SysDirs::new(bad).is_err(), "{bad:?} must be refused");
        }
        assert!(matches!(SysDirs::new(&format!(".{}", "a".repeat(64))), Err(SysDirError::TooLong(_))));
        assert!(SysDirs::new(".custom-sys_1").is_ok());
    }

    #[test]
    fn foreign_volume_is_detected_and_never_touched() {
        let directory = std::env::temp_dir().join(format!("sysdirs-foreign-{}", std::process::id()));
        let legacy = directory.join(LEGACY_SYS_DIR);
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(legacy.join("format.json"), b"{}").unwrap();
        let std = SysDirs::standard();
        assert_eq!(foreign_format(&directory, &std), Some(LEGACY_SYS_DIR));
        assert!(foreign_format_message(&directory, LEGACY_SYS_DIR, &std).contains("S3LITE_SYS_DIR=.minio.sys"));
        assert_eq!(foreign_format(&directory, &SysDirs::new(LEGACY_SYS_DIR).unwrap()), None);
        // Once the configured directory has its own format file the other volume is not reported.
        let own = directory.join(DEFAULT_SYS_DIR);
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(own.join("format.json"), b"{}").unwrap();
        assert_eq!(foreign_format(&directory, &std), None);
        assert!(legacy.join("format.json").is_file(), "the foreign volume is untouched");
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn lookup_reads_the_override_once() {
        let none = SysDirs::from_lookup(|_| None).unwrap();
        assert_eq!(none.meta(), DEFAULT_SYS_DIR);
        let blank = SysDirs::from_lookup(|_| Some("  ".into())).unwrap();
        assert_eq!(blank.meta(), DEFAULT_SYS_DIR);
        let set = SysDirs::from_lookup(|k| (k == ENV_SYS_DIR).then(|| " .minio.sys ".to_string())).unwrap();
        assert_eq!(set.meta(), LEGACY_SYS_DIR);
        assert!(SysDirs::from_lookup(|_| Some("a/b".into())).is_err());
    }
}
