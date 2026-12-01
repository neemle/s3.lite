use super::{Options, new_dir};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn later_rotation_recovers_after_a_log_file_cannot_be_created() {
    let directory = LogDirectory::new();
    let next = AtomicUsize::new(0);
    let name = Arc::new(move || match next.fetch_add(1, Ordering::Relaxed) {
        1 => "missing-parent/rotation-1.log".to_owned(),
        number => format!("rotation-{number}.log"),
    });
    let writer = new_dir(Options {
        directory: directory.path().to_string_lossy().into_owned(),
        maximum_file_size: 4,
        file_name_func: Some(name),
        compress: false,
    })
    .unwrap();

    assert_eq!(writer.write_from(b"111122223333").unwrap(), 12);
    let closed = writer.close();

    assert_eq!(std::fs::read(directory.path().join("rotation-0.log")).unwrap(), b"1111");
    assert_eq!(std::fs::read(directory.path().join("rotation-2.log")).unwrap(), b"3333");
    closed.unwrap();
}

struct LogDirectory(PathBuf);

impl LogDirectory {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("s3lite-logrotate-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for LogDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
