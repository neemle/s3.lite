use std::path::PathBuf;
use std::sync::atomic::Ordering;
use crate::it_tests::store::constants::SEQ;

/// A fresh directory path (not yet created) that is removed on drop, whatever it holds.
pub(super) struct Dir(pub(super) PathBuf);

impl Dir {
pub(super) fn new() -> Dir {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        Dir(std::env::temp_dir().join(format!("s3lite-logger-store-{}-{}", std::process::id(), n)))
    }

pub(super) fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
        let _ = std::fs::remove_file(&self.0);
    }
}
