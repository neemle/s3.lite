//! The entry of a directory listing or a stat answer that a `FileLister`/`FileCmder` hands to the sftp server (what
//! the `ls -l` long name and the SSH_FXP_ATTRS packet are made of).
use s3lite_sysio::fsmode::FileMode;
use s3lite_time::Timestamp;

#[derive(Clone, Debug, Default)]
pub struct FileInfo {
    pub name: String,
    pub size: i64,
    pub mode: FileMode,
    pub mod_time: Timestamp,
    pub is_dir: bool,
}

impl FileInfo {
    pub fn new(name: &str, size: i64, mode: FileMode, mod_time: Timestamp, is_dir: bool) -> FileInfo {
        FileInfo { name: name.to_string(), size, mode, mod_time, is_dir }
    }
}
