#![warn(unused_must_use)]
use crate::cmd::os_readdir_common::read_dir_n;
use crate::cmd::os_unix::list_entries;
use crate::cmd::xl_storage::XL_STORAGE_FORMAT_FILE_BACKUP;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_types::cmd::{LEGACY_DATA_DIR, XL_STORAGE_FORMAT_FILE_V1};
use s3lite_types::reloc::xl_consts::XL_STORAGE_FORMAT_FILE;
use std::collections::HashSet;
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

// Whether no key has anything in the tree of dirname: every file in it is a part of a data directory that no metadata
// names, or it has no file at all. That is what is left when a delete stops between the removal of xl.meta and the
// removal of the data. A key ends in a directory with xl.meta, or with xl.json on a drive never migrated.
//
// The search stops at the first other file. The directories it went through to get there are put in `seen`, and the
// question for one of them is answered from it: a walk that asks on its way down reads each directory once.
pub fn holds_only_left_over_data(host: &dyn XlStorageHost, dirname: &str, seen: &mut HashSet<String>) -> bool {
    !seen.remove(dirname) && !holds_a_key(host, dirname, seen)
}

// A directory that cannot be read counts as holding a key: it stays listed.
fn holds_a_key(host: &dyn XlStorageHost, dirname: &str, seen: &mut HashSet<String>) -> bool {
    // The first name settles an ordinary prefix without reading all of it.
    let Ok(first) = list_entries(host, dirname, Some(1)) else { return true };
    let Some(first) = first.first() else { return false };
    if leads_to_a_key(host, dirname, first, seen) {
        return true;
    }
    let Ok(entries) = list_entries(host, dirname, None) else { return true };
    entries.iter().filter(|entry| *entry != first).any(|entry| leads_to_a_key(host, dirname, entry, seen))
}

fn leads_to_a_key(host: &dyn XlStorageHost, dirname: &str, entry: &str, seen: &mut HashSet<String>) -> bool {
    let Some(child) = entry.strip_suffix(SLASH_SEPARATOR) else {
        return !(is_data_dir_name(dirname) && is_data_file_name(entry));
    };
    // Whatever has the name of metadata may be metadata that cannot be read: the name above it stays listed.
    if child == XL_STORAGE_FORMAT_FILE || child == XL_STORAGE_FORMAT_FILE_V1 {
        return true;
    }
    let child = path_join(&[dirname, child]);
    let found = holds_a_key(host, &child, seen);
    if found {
        seen.insert(child);
    }
    found
}

fn is_data_dir_name(dirname: &str) -> bool {
    let name = dirname.trim_end_matches(SLASH_SEPARATOR).rsplit(SLASH_SEPARATOR).next().unwrap_or_default();
    name == LEGACY_DATA_DIR || Uuid::parse_str(name).is_ok()
}

fn is_data_file_name(name: &str) -> bool {
    name == XL_STORAGE_FORMAT_FILE_BACKUP || name.starts_with("part.")
}
