#![warn(unused_must_use)]
use crate::cmd::os_readdir_common::read_dir_n;
use crate::cmd::os_unix::list_entries;
use crate::cmd::xl_storage::XL_STORAGE_FORMAT_FILE_BACKUP;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_types::cmd::LEGACY_DATA_DIR;
use uuid::Uuid;
use crate::host::XlStorageHost;

// Returns true if no error and there is no object or prefix inside this directory
pub fn is_dir_empty(host: &dyn XlStorageHost, dirname: &str, legacy: bool) -> bool {
    if legacy {
        // On filesystems such as btrfs, nfs this is not true, so fallback
        // to performing readdir() instead.
        let Ok(entries) = read_dir_n(host, dirname, 1) else { return false };
        return entries.is_empty();
    }
    use std::os::unix::fs::MetadataExt;
    let Ok(stat) = std::fs::metadata(dirname) else { return false };
    // stat.Mode&syscall.S_IFMT == syscall.S_IFDIR && stat.Nlink == 2
    stat.mode() & (libc::S_IFMT as u32) == (libc::S_IFDIR as u32) && stat.nlink() == 2
}

// Whether dirname holds nothing but data directories that no metadata names: what is left when a delete stops between the
// removal of xl.meta and the removal of the data. No key makes such a tree, since every key ends in a directory with xl.meta.
pub fn holds_only_left_over_data(host: &dyn XlStorageHost, dirname: &str) -> bool {
    // The first name settles an ordinary prefix without reading all of it.
    let Ok(first) = list_entries(host, dirname, Some(1)) else { return false };
    let Some(first) = first.first() else { return false };
    if !is_left_over_data(host, dirname, first) {
        return false;
    }
    let Ok(entries) = list_entries(host, dirname, None) else { return false };
    entries.iter().filter(|entry| *entry != first).all(|entry| is_left_over_data(host, dirname, entry))
}

// A directory of left over data, or a file of a data directory.
fn is_left_over_data(host: &dyn XlStorageHost, dirname: &str, entry: &str) -> bool {
    match entry.strip_suffix(SLASH_SEPARATOR) {
        Some(child) => holds_only_left_over_data(host, &path_join(&[dirname, child])),
        None => is_data_dir_name(dirname) && is_data_file_name(entry),
    }
}

fn is_data_dir_name(dirname: &str) -> bool {
    let name = dirname.trim_end_matches(SLASH_SEPARATOR).rsplit(SLASH_SEPARATOR).next().unwrap_or_default();
    name == LEGACY_DATA_DIR || Uuid::parse_str(name).is_ok()
}

fn is_data_file_name(name: &str) -> bool {
    name == XL_STORAGE_FORMAT_FILE_BACKUP || name.starts_with("part.")
}
