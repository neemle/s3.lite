//! DOS-83: every source file used to carry `#![allow(unused, ...)]`, and the `unused` group contains `unused_must_use`, the
//! lint that flags an `async fn` call whose future is never awaited and an ignored `Result`. A dropped future silently
//! skipped work (replication scheduling after PutObject, the start of a server task, ...). Each file that keeps the `unused`
//! allow must re-enable that one lint on the same line (a later attribute wins), and nobody may allow it explicitly.
use std::path::{Path, PathBuf};

fn rs_files(directory: &Path, out: &mut Vec<PathBuf>) {
    for dir in std::fs::read_dir(directory).unwrap() {
        let path = dir.unwrap().path();
        if path.is_dir() {
            rs_files(&path, out);
        } else if path.extension().map(|x| x == "rs").unwrap_or(false) {
            out.push(path);
        }
    }
}

#[test]
fn unused_must_use_stays_enabled() {
    let mut files = Vec::new();
    // the root facade plus every extracted crate (crates/*/src): the lint must hold wherever the code lives
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    rs_files(&root.join("src"), &mut files);
    for dir in std::fs::read_dir(root.join("crates")).unwrap() {
        let source = dir.unwrap().path().join("src");
        if source.is_dir() {
            rs_files(&source, &mut files);
        }
    }
    assert!(files.len() > 1500, "src walk found only {} files", files.len());
    let mut bad = Vec::new();
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        for (i, line) in text.lines().enumerate() {
            let trim_start = line.trim_start();
            if !trim_start.starts_with("#![allow(") && !trim_start.starts_with("#[allow(") {
                continue;
            }
            let allows_group = trim_start.contains("allow(unused,") || trim_start.contains("allow(unused)");
            let allows_lint = trim_start.contains("unused_must_use") && !trim_start.contains("warn(unused_must_use)");
            if allows_lint || (allows_group && !trim_start.contains("#![warn(unused_must_use)]")) {
                bad.push(format!("{}:{}", f.display(), i + 1));
            }
        }
    }
    assert!(bad.is_empty(), "unused_must_use is allowed (put `#![warn(unused_must_use)]` after the allow list): {:?}", bad);
}
