//! The name of the system directory of a drive (the volume that holds `format.json`, `config/`, `buckets/`,
//! `multipart/`, `tmp/`) and every name derived from it.
//!
//! The name is a deployment setting, not a constant: it is derived from the vendor name ([`super::vendor::Vendor::sys_volume`],
//! `.s3lite.sys` by default, selected by `VENDOR_COMPAT`), and the environment variable [`ENV_SYS_DIR`] overrides it for a
//! deployment that needs a different directory. The value is read once at boot, validated by [`SysDirs::new`], and carried as an
//! explicit value by the object layer, the drives and the format code. The name travels in inter-node storage REST calls as
//! the volume name, so all nodes of one cluster must use the same value.
//!
//! A drive that already holds a system volume of another vendor name is never opened or formatted: [`foreign_sys_dir`]
//! finds it and [`foreign_sys_dir_message`] explains the refusal.
#![warn(unused_must_use)]
use super::vendor::{self, ENV_VENDOR_COMPAT, Vendor};
use std::path::Path;
use std::sync::Arc;

/// Environment variable that overrides the system directory name.
pub const ENV_SYS_DIR: &str = "S3LITE_SYS_DIR";

const MAX_LEN: usize = 64;

/// The tail every vendor system volume name ends with (`.<vendor>.sys`).
const SYS_SUFFIX: &str = ".sys";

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
        Ok(Self::derive(name))
    }

    /// The volume names below `name`, which the caller has already validated.
    fn derive(name: &str) -> Self {
        Self(Arc::new(Names {
            meta: name.to_string(),
            multipart: format!("{name}/multipart"),
            tmp: format!("{name}/tmp"),
            trash: format!("{name}/tmp/.trash"),
            config: format!("{name}/config"),
            buckets: format!("{name}/buckets"),
        }))
    }

    /// The system directory of `vendor` (`.<vendor>.sys`); a vendor name is `[a-z0-9]+`, so the result is always valid.
    pub fn for_vendor(vendor: &Vendor) -> Self {
        Self::derive(&vendor.sys_volume())
    }

    /// The system directory of the process-global vendor profile ([`vendor::active`]).
    pub fn standard() -> Self {
        Self::for_vendor(vendor::active())
    }

    /// Reads the override from `lookup` (the process environment at boot; a blank value means "not set"); without one the
    /// system directory is the one of `vendor`.
    pub fn from_lookup(vendor: &Vendor, lookup: impl Fn(&str) -> Option<String>) -> Result<Self, SysDirError> {
        lookup(ENV_SYS_DIR)
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .map_or_else(|| Ok(Self::for_vendor(vendor)), |value| Self::new(&value))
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

/// Whether `name` has the shape of a vendor system volume: `.<something>.sys`.
fn is_vendor_sys_volume(name: &str) -> bool {
    name.len() > SYS_SUFFIX.len() + 1 && name.starts_with('.') && name.ends_with(SYS_SUFFIX)
}

/// A system volume of another vendor name at the root of a drive: the first directory (in name order) of the form
/// `.<something>.sys` other than the active system directory. Such a drive holds data written under another `VENDOR_COMPAT`
/// and must not be opened or formatted anew. Returns that directory name. The check only reads (it never creates, moves or
/// deletes anything); a missing or unreadable drive root has none.
pub fn foreign_sys_dir(drive_root: &Path, sys_dirs: &SysDirs) -> Option<String> {
    let entries = std::fs::read_dir(drive_root).ok()?;
    let mut found: Option<String> = None;
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else { continue };
        if !is_vendor_sys_volume(&name) || name == sys_dirs.meta() || !entry.path().is_dir() {
            continue;
        }
        found = Some(found.map_or(name.clone(), |best| best.min(name)));
    }
    found
}

/// The refusal text for [`foreign_sys_dir`]: what was found, what the server runs with, and what to do.
pub fn foreign_sys_dir_message(drive_root: &Path, found: &str, sys_dirs: &SysDirs, vendor: &Vendor) -> String {
    let data_vendor = found.trim_start_matches('.').trim_end_matches(SYS_SUFFIX);
    format!(
        "drive {} holds the system volume {found:?} of another vendor name, but this server runs with {ENV_VENDOR_COMPAT}={} (system volume {:?}); \
         start every node with {ENV_VENDOR_COMPAT}={data_vendor} to open that data (all nodes of a cluster need the same value); \
         nothing was changed on the drive",
        drive_root.display(),
        vendor.name(),
        sys_dirs.meta()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::kernel::objnames::SYS_RESERVED_BUCKET;
    use crate::domain::kernel::vendor_tests::compat_fixture;

    /// A fresh directory for one test, removed when the test ends.
    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let directory = std::env::temp_dir().join(format!("sysdirs-{tag}-{}", std::process::id()));
            std::fs::remove_dir_all(&directory).ok();
            std::fs::create_dir_all(&directory).unwrap();
            Self(directory)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }

    #[test]
    fn default_and_derived_names() {
        let dirs = SysDirs::for_vendor(&Vendor::default());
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
        let (_, compat_volume) = compat_fixture();
        for (name, expected) in [(".s3lite.sys", true), (".s3lite.sys/tmp", true), ("photos", false), (compat_volume.as_str(), false)] {
            assert_eq!(dirs.is_meta_bucket(name), expected, "{name}");
        }
        assert_eq!(SysDirs::standard(), dirs, "the process-global profile is the default one");
    }

    #[test]
    fn the_compat_profile_derives_the_layout_of_the_older_volume() {
        let (vendor, volume) = compat_fixture();
        let dirs = SysDirs::for_vendor(&vendor);
        assert_eq!(dirs.meta(), volume);
        assert_eq!(dirs.multipart(), format!("{volume}/multipart"));
        assert_eq!(dirs.tmp(), format!("{volume}/tmp"));
        assert_eq!(dirs.trash(), format!("{volume}/tmp/.trash"));
        assert_eq!(dirs.config(), format!("{volume}/config"));
        assert_eq!(dirs.buckets(), format!("{volume}/buckets"));
        assert_eq!(SysDirs::new(&volume).unwrap(), dirs);
    }

    #[test]
    fn invalid_names_are_refused() {
        assert_eq!(SysDirs::new(""), Err(SysDirError::Empty));
        for bad in ["sys", SYS_RESERVED_BUCKET.get(), "..", ".", ".a/b", ".a\\b", ".a b", ".a.", "./x", ".\u{e9}"] {
            assert!(SysDirs::new(bad).is_err(), "{bad:?} must be refused");
        }
        assert!(matches!(SysDirs::new(&format!(".{}", "a".repeat(64))), Err(SysDirError::TooLong(_))));
        assert!(SysDirs::new(".custom-sys_1").is_ok());
    }

    #[test]
    fn lookup_without_an_override_follows_the_vendor() {
        let (compat, volume) = compat_fixture();
        assert_eq!(SysDirs::from_lookup(&Vendor::default(), |_| None).unwrap().meta(), ".s3lite.sys");
        assert_eq!(SysDirs::from_lookup(&Vendor::default(), |_| Some("  ".into())).unwrap().meta(), ".s3lite.sys");
        assert_eq!(SysDirs::from_lookup(&compat, |_| None).unwrap().meta(), volume);
        assert_eq!(SysDirs::from_lookup(&compat, |key| (key != ENV_SYS_DIR).then_some(".other.sys".to_string())).unwrap().meta(), volume);
    }

    #[test]
    fn lookup_with_an_override_wins_over_the_vendor() {
        let set = SysDirs::from_lookup(&Vendor::default(), |key| (key == ENV_SYS_DIR).then(|| " .custom.sys ".to_string())).unwrap();
        assert_eq!(set.meta(), ".custom.sys");
        assert!(SysDirs::from_lookup(&Vendor::default(), |_| Some("a/b".into())).is_err());
    }

    #[test]
    fn a_drive_with_the_active_volume_only_or_empty_or_missing_is_not_foreign() {
        let scratch = Scratch::new("clean");
        let dirs = SysDirs::for_vendor(&Vendor::default());
        assert_eq!(foreign_sys_dir(&scratch.0, &dirs), None, "an empty drive");
        std::fs::create_dir_all(scratch.0.join(dirs.meta())).unwrap();
        std::fs::create_dir_all(scratch.0.join("photos")).unwrap();
        assert_eq!(foreign_sys_dir(&scratch.0, &dirs), None, "only the active volume and a bucket");
        assert_eq!(foreign_sys_dir(&scratch.0.join("absent"), &dirs), None, "a missing drive root");
    }

    #[test]
    fn a_system_volume_of_another_vendor_is_found_with_or_without_the_active_one_and_never_touched() {
        let scratch = Scratch::new("foreign");
        let (compat, volume) = compat_fixture();
        let default = SysDirs::for_vendor(&Vendor::default());
        let legacy_dir = scratch.0.join(&volume);
        std::fs::create_dir_all(&legacy_dir).unwrap();
        std::fs::write(legacy_dir.join("format.json"), b"{}").unwrap();
        assert_eq!(foreign_sys_dir(&scratch.0, &default), Some(volume.clone()), "no format file is needed, the directory is enough");
        assert_eq!(foreign_sys_dir(&scratch.0, &SysDirs::for_vendor(&compat)), None, "the same drive under the other profile");
        // The drive having its own volume as well does not make the foreign one acceptable.
        std::fs::create_dir_all(scratch.0.join(default.meta())).unwrap();
        assert_eq!(foreign_sys_dir(&scratch.0, &default), Some(volume.clone()));
        assert!(legacy_dir.join("format.json").is_file(), "the foreign volume is untouched");
    }

    #[test]
    fn only_directories_of_the_shape_dot_name_dot_sys_count_and_the_first_in_name_order_is_named() {
        let scratch = Scratch::new("shape");
        let default = SysDirs::for_vendor(&Vendor::default());
        for ignored in [".sys", "..sys", ".other.sys.bak", "other.sys", ".other", ".tier-test"] {
            std::fs::create_dir_all(scratch.0.join(ignored)).unwrap();
        }
        std::fs::write(scratch.0.join(".file.sys"), b"a file is not a volume").unwrap();
        assert_eq!(foreign_sys_dir(&scratch.0, &default), None);
        std::fs::create_dir_all(scratch.0.join(".zeta.sys")).unwrap();
        std::fs::create_dir_all(scratch.0.join(".alpha.sys")).unwrap();
        std::fs::create_dir_all(scratch.0.join(".mid.sys")).unwrap();
        assert_eq!(foreign_sys_dir(&scratch.0, &default), Some(".alpha.sys".to_string()));
        let custom = SysDirs::new(".alpha.sys").unwrap();
        assert_eq!(foreign_sys_dir(&scratch.0, &custom), Some(".mid.sys".to_string()), "the active name is skipped whatever it is");
    }

    #[cfg(unix)]
    #[test]
    fn a_name_that_is_not_text_is_never_a_system_volume() {
        use std::os::unix::ffi::OsStringExt;
        let scratch = Scratch::new("bytes");
        let raw = std::ffi::OsString::from_vec(b".\xff.sys".to_vec());
        std::fs::create_dir_all(scratch.0.join(raw)).unwrap();
        assert_eq!(foreign_sys_dir(&scratch.0, &SysDirs::for_vendor(&Vendor::default())), None);
    }

    #[test]
    fn the_refusal_names_the_found_directory_the_active_setting_and_the_way_out() {
        let (compat, volume) = compat_fixture();
        let default = SysDirs::for_vendor(&Vendor::default());
        let message = foreign_sys_dir_message(Path::new("/drives/d1"), &volume, &default, &Vendor::default());
        assert!(message.contains("/drives/d1"), "{message}");
        assert!(message.contains(&format!("{volume:?}")), "{message}");
        assert!(message.contains("VENDOR_COMPAT=s3lite"), "the active setting: {message}");
        assert!(message.contains(".s3lite.sys"), "{message}");
        assert!(message.contains(&format!("VENDOR_COMPAT={}", compat.name())), "the setting that opens the found data: {message}");
        assert!(message.ends_with("nothing was changed on the drive"), "{message}");
    }
}
