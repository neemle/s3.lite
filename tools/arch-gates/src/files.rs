//! Walking the source tree and the files of a gate. Every failure to read is an error: a gate that skips what it cannot
//! read passes on it.

use std::fs;
use std::path::{Path, PathBuf};

pub fn name_of(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The entries of a folder by name.
pub fn entries(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let fail = |e: std::io::Error| format!("cannot list {}: {e}", dir.display());
    let mut out = fs::read_dir(dir).map_err(fail)?.map(|e| e.map(|e| e.path())).collect::<Result<Vec<_>, _>>().map_err(fail)?;
    out.sort();
    Ok(out)
}

/// The `.rs` files below `top` (which may be a link), sorted. A folder that is a link, or that `skip` names, is not entered.
pub fn rust_files(top: &Path, skip: &dyn Fn(&str) -> bool) -> Result<Vec<PathBuf>, String> {
    let (mut out, mut dirs) = (Vec::new(), vec![top.to_path_buf()]);
    while let Some(dir) = dirs.pop() {
        for path in entries(&dir)? {
            if path.is_dir() {
                if !path.is_symlink() && !skip(&name_of(&path)) {
                    dirs.push(path);
                }
            } else if name_of(&path).ends_with(".rs") {
                out.push(path);
            }
        }
    }
    out.sort();
    Ok(out)
}

pub fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

pub fn write(path: &Path, text: &str) -> Result<(), String> {
    fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))
}
