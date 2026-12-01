use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use s3lite_kernel::pkg::envname;

pub(crate) struct FixtureFile(PathBuf);

impl FixtureFile {
    pub(crate) fn new(data: &[u8]) -> Self {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        let scratch = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.check");
        fs::create_dir_all(&scratch).unwrap();
        let number = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = scratch.join(format!("config-test-{}-{time}-{number}", std::process::id()));
        let mut writer = OpenOptions::new().create_new(true).write(true).open(&path).unwrap();
        let fixture = Self(path);
        writer.write_all(data).unwrap();
        fixture
    }

    pub(crate) fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }
}

impl Drop for FixtureFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub(crate) struct EnvOverride<'a>(&'a str);

impl<'a> EnvOverride<'a> {
    pub(crate) fn set(name: &'a str, value: &str) -> Self {
        envname::override_var(name, Some(value));
        Self(name)
    }

    pub(crate) fn hide(name: &'a str) -> Self {
        envname::override_var(name, None);
        Self(name)
    }
}

impl Drop for EnvOverride<'_> {
    fn drop(&mut self) {
        envname::drop_override(self.0);
    }
}
