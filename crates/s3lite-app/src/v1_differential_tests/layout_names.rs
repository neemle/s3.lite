//! Names that depend on the naming set: the system directory, the prefixes of stored metadata keys.

use s3lite_kernel::domain::kernel::metaprefix::{MetaPrefix, has_internal_prefix};
use s3lite_kernel::domain::kernel::sysdirs::{SysDirs, foreign_sys_dir, foreign_sys_dir_message, sys_dirs_of_drives};
use s3lite_kernel::domain::kernel::vendor::Vendor;
use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_stored_model::LayoutError;
use s3lite_v1_layout::{NamingSettings, RootEntry, V1Layout};
use std::path::{Path, PathBuf};

/// A drive root with the given directories, removed when the test ends.
struct Drive {
    root: PathBuf,
    directories: Vec<String>,
}

impl Drive {
    fn with(tag: &str, directories: &[&str]) -> Self {
        let root = std::env::temp_dir().join(format!("v1-differential-{tag}-{}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(&root).unwrap();
        for name in directories {
            std::fs::create_dir_all(root.join(name)).unwrap();
        }
        let directories = directories.iter().map(ToString::to_string).collect();
        Self { root, directories }
    }

    fn entries(&self) -> Vec<RootEntry> {
        let entry = |name: &String| RootEntry {
            name: name.clone(),
            is_directory: true,
        };
        self.directories.iter().map(entry).collect()
    }
}

impl Drop for Drive {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.root).ok();
    }
}

fn select(vendor: &str, internal_prefix: Option<&str>, drives: &[Vec<RootEntry>]) -> Result<V1Layout, LayoutError> {
    let settings = NamingSettings {
        vendor,
        internal_prefix,
    };
    V1Layout::select(&settings, drives)
}

/// The system directory the server takes for drives it then does not refuse.
fn old_directory(vendor: &Vendor, root: &Path) -> Option<String> {
    let chosen: SysDirs = sys_dirs_of_drives(vendor, &[root]).ok()?;
    let foreign = foreign_sys_dir(root, &chosen);
    foreign.is_none().then(|| chosen.meta().to_string())
}

#[test]
fn both_choose_the_same_system_directory_or_both_refuse() {
    let cases: [(&str, &str, &[&str]); 8] = [
        ("new", "s3lite", &[]),
        ("own", "s3lite", &[".s3lite.sys", "bucket"]),
        ("foreign", "s3lite", &[".minio.sys"]),
        ("dots", "s3lite", &["..sys", ".sys", "a.sys"]),
        ("fresh", "minio", &["bucket"]),
        ("kept", "minio", &[".s3lite.sys"]),
        ("both", "minio", &[".s3lite.sys", ".minio.sys"]),
        ("third", "minio", &[".acme.sys"]),
    ];
    for (tag, name, directories) in cases {
        let drive = Drive::with(tag, directories);
        let new = select(name, None, &[drive.entries()]).ok();
        let new = new.map(|layout| layout.names().system_directory.clone());
        assert_eq!(old_directory(&Vendor::new(name).unwrap(), &drive.root), new, "{tag}");
    }
}

#[test]
fn difference_a_foreign_drive_is_no_longer_named() {
    let drive = Drive::with("named", &[".minio.sys"]);
    let vendor = Vendor::default();
    let chosen = SysDirs::for_vendor(&vendor);
    let old = foreign_sys_dir_message(&drive.root, ".minio.sys", &chosen, &vendor);
    let new = select("", None, &[drive.entries()]).unwrap_err().to_string();
    assert!(old.contains(&drive.root.display().to_string()), "{old}");
    assert_eq!(new, "a drive holds the system directory of another product");
}

/// The prefix of stored internal keys each side takes a setting for.
fn prefixes(vendor: &str, value: &str) -> (Option<String>, Option<String>) {
    let old = MetaPrefix::parse_for(&Vendor::new(vendor).unwrap(), value).ok();
    let new = select(vendor, Some(value), &[]).ok();
    let old = old.map(|prefix| prefix.lower().to_string());
    (old, new.map(|layout| layout.names().internal_prefix.clone()))
}

#[test]
fn both_read_a_prefix_setting_alike() {
    let values = [
        "s3lite",
        " X-S3LITE-Internal- ",
        "x-s3lite-internal",
        "upstream",
        "x-minio-internal-",
        "x-s3lite-",
        "bogus",
    ];
    for name in ["s3lite", "minio"] {
        for value in values {
            let (old, new) = prefixes(name, value);
            assert_eq!(old, new, "{name} {value:?}");
        }
    }
}

#[test]
fn difference_a_prefix_setting_with_two_dashes_is_refused_by_the_crate() {
    for value in ["x-s3lite-internal--", "s3lite--"] {
        let (old, new) = prefixes("s3lite", value);
        assert_eq!(old.as_deref(), Some("x-s3lite-internal-"), "{value}");
        assert_eq!(new, None, "{value}");
    }
}

#[test]
fn both_know_the_same_internal_keys_of_the_default_naming() {
    let keys = [
        "x-s3lite-internal-a",
        "X-S3lite-Internal-a",
        "x-s3lite-internal-",
        "x-s3lite-meta-a",
        "y-s3lite-internal-a",
        "x-internal-",
        "content-type",
        "xé",
        "",
    ];
    for key in keys {
        let new = V1Layout::default().internal_name(key).is_some();
        assert_eq!(has_internal_prefix(key), new, "{key}");
    }
}
