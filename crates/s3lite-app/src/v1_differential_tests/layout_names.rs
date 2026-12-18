//! Names that depend on the naming set: the system directory, the prefixes of stored metadata keys.

use super::spelled;
use s3lite_kernel::domain::kernel::metaprefix::{MetaPrefix, has_internal_prefix};
use s3lite_kernel::domain::kernel::sysdirs::{SysDirs, foreign_sys_dir, sys_dirs_of_drives};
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
        ("foreign", "s3lite", &[spelled(".{v}.sys")]),
        ("dots", "s3lite", &["..sys", ".sys", "a.sys"]),
        ("fresh", spelled("{v}"), &["bucket"]),
        ("kept", spelled("{v}"), &[".s3lite.sys"]),
        ("both", spelled("{v}"), &[".s3lite.sys", spelled(".{v}.sys")]),
        ("third", spelled("{v}"), &[".acme.sys"]),
    ];
    for (tag, name, directories) in cases {
        let drive = Drive::with(tag, directories);
        let new = select(name, None, &[drive.entries()]).ok();
        let new = new.map(|layout| layout.names().system_directory.clone());
        assert_eq!(old_directory(&Vendor::new(name).unwrap(), &drive.root), new, "{tag}");
    }
}

#[test]
fn both_name_the_drive_and_the_directory_of_another_product() {
    let drive = Drive::with("named", &[spelled(".{v}.sys"), ".acme.sys"]);
    let chosen = SysDirs::for_vendor(&Vendor::default());
    let old = foreign_sys_dir(&drive.root, &chosen).map(|name| (0, name));
    assert_eq!(V1Layout::foreign_directory("", &[drive.entries()]), old);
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
        spelled("x-{v}-internal-"),
        "x-s3lite-",
        "bogus",
    ];
    for name in ["s3lite", spelled("{v}")] {
        for value in values {
            let (old, new) = prefixes(name, value);
            assert_eq!(old, new, "{name} {value:?}");
        }
    }
}

#[test]
fn both_read_a_prefix_setting_with_trailing_dashes_alike() {
    let values = ["x-s3lite-internal--", "s3lite--", "x-s3lite-internal---", spelled("x-{v}-internal--"), "upstream--"];
    for name in ["s3lite", spelled("{v}")] {
        for value in values {
            let (old, new) = prefixes(name, value);
            assert_eq!(old, new, "{name} {value:?}");
        }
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
