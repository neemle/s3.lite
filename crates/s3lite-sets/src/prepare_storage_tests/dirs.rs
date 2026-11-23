use crate::cmd::ObjectLayerDeps;
use std::path::PathBuf;

/// Temporary drives, removed with the value.
pub(super) struct Dirs {
    pub(super) paths: Vec<PathBuf>,
}

impl Dirs {
pub(super) fn new(tag: &str, count: usize) -> Dirs {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().subsec_nanos();
        let paths: Vec<PathBuf> = (0..count).map(|drive| std::env::temp_dir().join(format!("s3lite-prep-{tag}-{}-{nanos}-{drive}", std::process::id()))).collect();
        for path in &paths {
            std::fs::create_dir_all(path).expect("a drive directory");
        }
        Dirs { paths }
    }

pub(super) fn strings(&self) -> Vec<String> {
        self.paths.iter().map(|path| path.to_string_lossy().to_string()).collect()
    }

/// The drive is a regular file, which no storage can open.
    pub(super) fn make_a_file(&self, drive: usize) {
        std::fs::remove_dir_all(&self.paths[drive]).expect("the directory");
        std::fs::write(&self.paths[drive], b"not a drive").expect("a file in place of the drive");
    }

pub(super) fn format_file(&self, drive: usize, deps: &ObjectLayerDeps) -> PathBuf {
        self.paths[drive].join(deps.sys.meta()).join("format.json")
    }
}

impl Drop for Dirs {
    fn drop(&mut self) {
        for path in &self.paths {
            let _ = std::fs::remove_dir_all(path);
            let _ = std::fs::remove_file(path);
        }
    }
}
