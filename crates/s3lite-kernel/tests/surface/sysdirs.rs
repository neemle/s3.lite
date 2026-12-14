use std::path::Path;

use s3lite_kernel::domain::kernel::vendor::Vendor;
use s3lite_kernel::domain::kernel::sysdirs::{SysDirError, SysDirs, foreign_sys_dir, foreign_sys_dir_message, sys_dirs_of_drives};
use s3lite_kernel::domain::kernel::objnames::SYS_RESERVED_BUCKET;
use crate::vendor_tests::compat_fixture;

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
