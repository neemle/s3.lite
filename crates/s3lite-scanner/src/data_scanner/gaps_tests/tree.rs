use std::path::PathBuf;

// ----------------------------------------------------------------------------- the folder scanner

/// A directory tree in the temporary directory, removed with the value.
pub(super) struct Tree(pub(super) PathBuf);

impl Tree {
pub(super) fn new(tag: &str) -> Tree {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
        let root = std::env::temp_dir().join(format!("s3lite-folder-scan-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(root.join("bucket")).unwrap();
        Tree(root)
    }

pub(super) fn file(&self, relative: &str, size: usize) {
        let path = self.0.join("bucket").join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![b'x'; size]).unwrap();
    }

pub(super) fn root(&self) -> &str {
        self.0.to_str().unwrap()
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
