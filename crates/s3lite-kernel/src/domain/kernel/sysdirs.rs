//! The name of the system directory of a drive (the volume that holds `format.json`, `config/`, `buckets/`,
//! `multipart/`, `tmp/`) and every name derived from it.
//!
//! The name is not a constant and not a setting of its own: it follows from the vendor name
//! ([`super::vendor::Vendor::sys_volume`], `.s3lite.sys` by default, selected by `VENDOR_COMPAT`). The one exception is
//! decided by [`sys_dirs_of_drives`]: under another vendor name, drives that hold the volume of the default name and no volume
//! of their own are served from the one they hold. The value is chosen once at boot and carried as an explicit value by the
//! object layer, the drives and the format code. The name travels in inter-node storage REST calls as the volume name, so all
//! nodes of one cluster must end up with the same one.
//!
//! A drive that already holds a system volume of another vendor name is never opened or formatted: [`foreign_sys_dir`]
//! finds it and [`foreign_sys_dir_message`] explains the refusal.
#![warn(unused_must_use)]
use super::vendor::{self, ENV_VENDOR_COMPAT, Vendor};
use std::path::Path;
use std::sync::Arc;

const MAX_LEN: usize = 64;

/// The tail every vendor system volume name ends with (`.<vendor>.sys`).
pub(super) const SYS_SUFFIX: &str = ".sys";

/// Why a system directory name was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SysDirError {
    #[error("the system directory name is empty")]
    Empty,
    #[error("the system directory name {0:?} is longer than {MAX_LEN} bytes")]
    TooLong(String),
    #[error("the system directory name {0:?} must start with '.' so that it can never be a bucket name")]
    NotHidden(String),
    #[error("the system directory name {0:?} is not a single path component of letters, digits, '.', '_' and '-'")]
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

/// Why no system directory could be chosen: the drives hold both the volume of the default name and the one of the vendor.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "drive {default_drive} holds the system volume {default_volume:?} and drive {own_drive} holds {own_volume:?}: with \
     {ENV_VENDOR_COMPAT}={vendor} the volume {default_volume:?} is only used when no drive holds {own_volume:?}; find out which \
     of the two holds the data of this deployment and move the other one off every drive; nothing was changed on any drive"
)]
pub struct TwoSysVolumes {
    vendor: String,
    default_volume: String,
    default_drive: String,
    own_volume: String,
    own_drive: String,
}

/// The system directory of a server of `vendor` over the local drives at `drive_roots`: the volume of `vendor`, except that a
/// non-default vendor takes the volume of the default name when a drive holds it and no drive holds its own (a drive without
/// either, a new one, does not count). Under the default name the drives are not looked at. The check only reads.
pub fn sys_dirs_of_drives(vendor: &Vendor, drive_roots: &[&Path]) -> Result<SysDirs, TwoSysVolumes> {
    let own = SysDirs::for_vendor(vendor);
    if vendor.is_default() {
        return Ok(own);
    }
    let default = SysDirs::for_vendor(&Vendor::default());
    let (mut default_drive, mut own_drive) = (None, None);
    for &root in drive_roots {
        if root.join(default.meta()).is_dir() {
            default_drive.get_or_insert(root);
        }
        if root.join(own.meta()).is_dir() {
            own_drive.get_or_insert(root);
        }
    }
    match (default_drive, own_drive) {
        (None, _) => Ok(own),
        (Some(_), None) => Ok(default),
        (Some(default_drive), Some(own_drive)) => Err(TwoSysVolumes {
            vendor: vendor.name().to_string(),
            default_volume: default.meta().to_string(),
            default_drive: default_drive.display().to_string(),
            own_volume: own.meta().to_string(),
            own_drive: own_drive.display().to_string(),
        }),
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
        for bad in ["sys", SYS_RESERVED_BUCKET, "..", ".", ".a/b", ".a\\b", ".a b", ".a.", "./x", ".\u{e9}"] {
            assert!(SysDirs::new(bad).is_err(), "{bad:?} must be refused");
        }
        assert!(matches!(SysDirs::new(&format!(".{}", "a".repeat(64))), Err(SysDirError::TooLong(_))));
        assert!(SysDirs::new(".custom-sys_1").is_ok());
    }

    #[test]
    fn the_default_name_takes_its_own_volume_whatever_the_drives_hold() {
        let scratch = Scratch::new("choose-default");
        let (_, volume) = compat_fixture();
        std::fs::create_dir_all(scratch.0.join(volume)).unwrap();
        assert_eq!(sys_dirs_of_drives(&Vendor::default(), &[scratch.0.as_path()]).unwrap().meta(), ".s3lite.sys");
    }

    #[test]
    fn another_name_takes_its_own_volume_unless_the_drives_hold_the_default_one_only() {
        let scratch = Scratch::new("choose-compat");
        let (compat, volume) = compat_fixture();
        let (first, second) = (scratch.0.join("d1"), scratch.0.join("d2"));
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        let chosen = || sys_dirs_of_drives(&compat, &[first.as_path(), second.as_path()]);
        assert_eq!(chosen().unwrap().meta(), volume, "new drives");
        std::fs::create_dir_all(second.join(&volume)).unwrap();
        assert_eq!(chosen().unwrap().meta(), volume, "drives of its own");
        std::fs::remove_dir_all(second.join(&volume)).unwrap();
        std::fs::create_dir_all(second.join(".s3lite.sys")).unwrap();
        assert_eq!(chosen().unwrap().meta(), ".s3lite.sys", "one drive holds the default volume, the other is new");
        std::fs::create_dir_all(first.join(".s3lite.sys")).unwrap();
        assert_eq!(chosen().unwrap().meta(), ".s3lite.sys", "both hold it");
    }

    #[test]
    fn drives_with_both_volumes_are_refused_with_the_two_drives_named() {
        let scratch = Scratch::new("choose-both");
        let (compat, volume) = compat_fixture();
        let (first, second) = (scratch.0.join("d1"), scratch.0.join("d2"));
        std::fs::create_dir_all(first.join(".s3lite.sys")).unwrap();
        std::fs::create_dir_all(second.join(&volume)).unwrap();
        let roots = [first.as_path(), second.as_path()];
        let disagreeing = sys_dirs_of_drives(&compat, &roots).unwrap_err().to_string();
        std::fs::create_dir_all(first.join(&volume)).unwrap();
        let on_one_drive = sys_dirs_of_drives(&compat, &[first.as_path()]).unwrap_err().to_string();
        let name = format!("VENDOR_COMPAT={}", compat.name());
        for (message, own_drive) in [(disagreeing, &second), (on_one_drive, &first)] {
            for part in [first.display().to_string(), own_drive.display().to_string(), ".s3lite.sys".to_string(), volume.clone(), name.clone()] {
                assert!(message.contains(&part), "{part} in {message}");
            }
            assert!(message.ends_with("nothing was changed on any drive"), "{message}");
        }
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
