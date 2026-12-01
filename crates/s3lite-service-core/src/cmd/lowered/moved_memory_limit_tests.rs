use super::*;
use std::path::{Path, PathBuf};

struct MemoryFiles(PathBuf);

impl MemoryFiles {
    fn new() -> Self {
        let directory = std::env::temp_dir().join(format!("s3lite-cgroup-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        Self(directory)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for MemoryFiles {
    fn drop(&mut self) {
        for name in ["memory.max", "memory.limit_in_bytes"] {
            let _ = std::fs::remove_file(self.file(name));
        }
        let _ = std::fs::remove_dir(&self.0);
    }
}

fn cgroup_limit(v2: &Path, v1: &Path) -> u64 {
    cgroup_limit_of(&[v2.to_str().unwrap(), v1.to_str().unwrap()])
}

#[test]
fn the_first_readable_cgroup_limit_controls_the_memory_budget() {
    let files = MemoryFiles::new();
    let v1 = files.file("memory.limit_in_bytes");
    let v2 = files.file("memory.max");
    assert_eq!(cgroup_limit(&v2, &v1), 0);
    std::fs::write(&v1, b"1073741824\n").unwrap();
    assert_eq!(cgroup_limit(&v2, &v1), 1 << 30);

    std::fs::write(&v2, b"536870912\n").unwrap();
    assert_eq!(cgroup_limit(&v2, &v1), 1 << 29);
    std::fs::write(&v2, b"max\n").unwrap();
    assert_eq!(cgroup_limit(&v2, &v1), 0);

    std::fs::remove_file(&v2).unwrap();
    std::fs::write(&v1, b"9223372036854771712\n").unwrap();
    assert_eq!(cgroup_limit(&v2, &v1), 0);
}

#[test]
fn memory_estimates_use_the_cgroup_budget_before_host_memory_and_include_headroom() {
    assert_eq!(available_memory_of(1_000_000, Some(2_000_000)), 900_000);
    assert_eq!(available_memory_of(0, Some(2_000_000)), 1_800_000);
    assert_eq!(available_memory_of(0, None), 4 << 30);
    assert!(available_memory() > 0);
}
