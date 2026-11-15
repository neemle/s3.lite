use super::*;
use crate::prelude::*;
use chrono::{DateTime, Utc};
use s3lite_sysio::fsmode::FileMode;

pub type Time = crate::domain::kernel::gotime::Time;

/// A FileInfo describes a file (Go: interface; a concrete struct here).
#[derive(Clone, Debug)]
pub struct FileInfo {
    pub name: String,
    pub size: i64,
    pub mode: FileMode,
    pub modTime: Time,
    pub isDir: bool,
    /// underlying data source (can return None); defaults to the `std::fs::Metadata`
    pub sys: Option<Arc<dyn std::any::Any + Send + Sync>>,
    pub md: Option<std::fs::Metadata>,
}

impl FileInfo {
    pub fn new(name: &str, size: i64, mode: FileMode, modTime: Time, isDir: bool) -> FileInfo {
        FileInfo { name: name.to_string(), size, mode, modTime, isDir, sys: None, md: None }
    }

    /// base name of the file
    pub fn Name(&self) -> String {
        self.name.clone()
    }
    /// length in bytes for regular files; system-dependent for others
    pub fn Size(&self) -> i64 {
        self.size
    }
    /// file mode bits
    pub fn Mode(&self) -> FileMode {
        self.mode
    }
    /// modification time
    pub fn ModTime(&self) -> Time {
        self.modTime
    }
    /// abbreviation for Mode().IsDir()
    pub fn IsDir(&self) -> bool {
        self.isDir
    }
    /// underlying data source: the value stored by the creator, else the `std::fs::Metadata`
    /// (downcast with `.downcast_ref::<std::fs::Metadata>()`), else `&()`.
    pub fn Sys(&self) -> &(dyn std::any::Any + Send + Sync) {
        if let Some(s) = &self.sys {
            return &**s;
        }
        if let Some(m) = &self.md {
            return m;
        }
        &()
    }
}

fn baseName(name: &str) -> String {
    let t = name.trim_end_matches(|c| c == '/' || (cfg!(windows) && c == '\\'));
    if t.is_empty() {
        return if name.is_empty() { ".".to_string() } else { "/".to_string() };
    }
    match t.rfind(|c| c == '/' || (cfg!(windows) && c == '\\')) {
        Some(i) => t[i + 1..].to_string(),
        None => t.to_string(),
    }
}

pub(super) fn fileInfoFromMetadata(name: &str, md: std::fs::Metadata) -> FileInfo {
    let mode = FileMode::from_metadata(&md);
    let modTime: Time = crate::domain::kernel::gotime::Time(md.modified().map(|t| DateTime::<Utc>::from(t)).unwrap_or_default());
    FileInfo { name: baseName(name), size: md.len() as i64, mode, modTime, isDir: md.is_dir(), sys: None, md: Some(md) }
}

/// Stat returns a FileInfo describing the named file (follows symlinks).
pub fn Stat(name: &str) -> Result<FileInfo> {
    match std::fs::metadata(name) {
        Ok(md) => Ok(fileInfoFromMetadata(name, md)),
        Err(e) => Err(pathErr("stat", name, e)),
    }
}

/// Lstat returns a FileInfo describing the named file; if the file is a symbolic link, the FileInfo describes the link.
pub fn Lstat(name: &str) -> Result<FileInfo> {
    match std::fs::symlink_metadata(name) {
        Ok(md) => Ok(fileInfoFromMetadata(name, md)),
        Err(e) => Err(pathErr("lstat", name, e)),
    }
}
