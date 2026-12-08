//! The queue directory of a target: named after the vendor; the default profile keeps the one an earlier build wrote.
use super::*;

/// A fresh queue directory, removed when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let directory = std::env::temp_dir().join(format!("store-dir-{tag}-{}", std::process::id()));
        std::fs::remove_dir_all(&directory).ok();
        std::fs::create_dir_all(&directory).unwrap();
        Self(directory)
    }

    fn resolve(&self, vendor: &Vendor) -> PathBuf {
        store_dir_of(vendor, self.0.to_str().unwrap(), "webhook", "1")
    }

    fn make(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(&path).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

#[test]
fn a_new_queue_is_named_after_the_vendor() {
    let scratch = Scratch::new("new");
    assert_eq!(store_dir(scratch.0.to_str().unwrap(), "webhook", "1"), scratch.0.join("s3lite-webhook-1"));
    assert_eq!(scratch.resolve(&Vendor::new("older").unwrap()), scratch.0.join("older-webhook-1"));
    let absent = scratch.0.join("absent");
    assert_eq!(store_dir(absent.to_str().unwrap(), "webhook", "1"), absent.join("s3lite-webhook-1"));
}

#[test]
fn the_default_profile_keeps_the_directory_of_an_earlier_build() {
    let scratch = Scratch::new("earlier");
    for other in ["older-webhook-2", "older-redis-1", "a-b-webhook-1", "-webhook-1", "Old-webhook-1", "webhook-1"] {
        scratch.make(other);
    }
    std::fs::write(scratch.0.join("aaa-webhook-1"), b"a file is no queue").unwrap();
    assert_eq!(scratch.resolve(&Vendor::default()), scratch.0.join("s3lite-webhook-1"), "none of those is this target");
    let second = scratch.make("zeta-webhook-1");
    assert_eq!(scratch.resolve(&Vendor::default()), second);
    let first = scratch.make("older-webhook-1");
    assert_eq!(scratch.resolve(&Vendor::default()), first, "the first in name order");
    let own = scratch.make("s3lite-webhook-1");
    assert_eq!(scratch.resolve(&Vendor::default()), own, "its own directory wins");
}

#[test]
fn a_compatibility_profile_never_takes_the_directory_of_another_name() {
    let scratch = Scratch::new("compat");
    scratch.make("zeta-webhook-1");
    assert_eq!(scratch.resolve(&Vendor::new("older").unwrap()), scratch.0.join("older-webhook-1"));
}
