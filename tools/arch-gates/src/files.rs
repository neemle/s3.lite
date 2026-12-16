//! Walking the source tree and the files of a gate. Every failure to read is an error: a gate that skips what it cannot
//! read passes on it.

use std::fs;
use std::io::Error;
use std::path::{Path, PathBuf};

pub fn name_of(path: &Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The entries of a folder by name.
pub fn entries(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let fail = |error: Error| format!("cannot list {}: {error}", dir.display());
    let listed = fs::read_dir(dir).map_err(fail)?;
    let mut out = listed.map(|entry| entry.map(|found| found.path())).collect::<Result<Vec<_>, _>>().map_err(fail)?;
    out.sort();
    Ok(out)
}

/// The `.rs` files below `top` (which may be a link), sorted. A folder that is a link, or that `skip` names, is not entered.
pub fn rust_files(top: &Path, skip: &dyn Fn(&str) -> bool) -> Result<Vec<PathBuf>, String> {
    let (mut out, mut dirs) = (Vec::new(), vec![top.to_path_buf()]);
    while let Some(dir) = dirs.pop() {
        let (folders, found): (Vec<_>, Vec<_>) = entries(&dir)?.into_iter().partition(|path| path.is_dir());
        dirs.extend(folders.into_iter().filter(|path| !path.is_symlink() && !skip(&name_of(path))));
        out.extend(found.into_iter().filter(|path| name_of(path).ends_with(".rs")));
    }
    out.sort();
    Ok(out)
}

pub fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))
}

pub fn write(path: &Path, text: &str) -> Result<(), String> {
    fs::write(path, text).map_err(|error| format!("cannot write {}: {error}", path.display()))
}
