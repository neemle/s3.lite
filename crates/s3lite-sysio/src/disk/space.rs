//! Capacity of the file system that holds a path, and the root disk test.
use anyhow::{bail, Result};
use std::os::unix::fs::MetadataExt;

/// Capacity, inodes, file system type and device numbers of a volume.
#[derive(Debug, Clone, Default)]
pub struct Info {
    /// Total size of the volume in bytes (without the blocks reserved for root).
    pub total: u64,
    /// Bytes available to an unprivileged process.
    pub free: u64,
    /// `total - free`.
    pub used: u64,
    /// Total inodes.
    pub files: u64,
    /// Free inodes.
    pub ffree: u64,
    /// File system type name, `UNKNOWN` for a magic number the table does not list.
    pub fs_type: String,
    /// Major device number of the volume.
    pub major: u32,
    /// Minor device number of the volume.
    pub minor: u32,
}

impl Info {
    /// The numbers of a `statfs` answer for the volume on device `device`. The arithmetic is the unsigned 64 bit
    /// arithmetic of the reference: it wraps instead of trapping, and the free space of a corrupted file system (XFS
    /// can report more free than total space) is rejected.
    fn from_statfs(stats: &libc::statfs, device: u64, path: &str) -> Result<Info> {
        let block_size = stats.f_frsize as u64;
        let reserved_blocks = stats.f_bfree.wrapping_sub(stats.f_bavail);
        let total = block_size.wrapping_mul(stats.f_blocks.wrapping_sub(reserved_blocks));
        let free = block_size.wrapping_mul(stats.f_bavail);
        if free > total {
            bail!("detected free space ({free}) > total drive space ({total}), fs corruption at ({path}). please run 'fsck'");
        }
        Ok(Info {
            total,
            free,
            used: total - free,
            files: stats.f_files,
            ffree: stats.f_ffree,
            fs_type: fs_type_name(stats.f_type).to_string(),
            major: libc::major(device),
            minor: libc::minor(device),
        })
    }
}

/// The name of the file system with the `statfs` magic number `magic`.
fn fs_type_name(magic: i64) -> &'static str {
    match magic {
        0x1021994 => "TMPFS",
        0x137d => "EXT",
        0x4244 => "HFS",
        0x4d44 => "MSDOS",
        0x5265_4973 => "REISERFS",
        0x5346_544e => "NTFS",
        0x5846_5342 => "XFS",
        0x6175_6673 => "AUFS",
        0x6969 => "NFS",
        0xef51 => "EXT2OLD",
        0xef53 => "EXT4",
        0xf15f => "ecryptfs",
        0x794c_7630 => "overlayfs",
        0x2fc1_2fc1 => "zfs",
        0xff53_4d42 => "cifs",
        0x5346_4846 => "wslfs",
        _ => "UNKNOWN",
    }
}

fn statfs(path: &str) -> std::io::Result<libc::statfs> {
    let path = std::ffi::CString::new(path)?;
    // SAFETY: `statfs` is plain old data, an all-zero value is valid.
    let mut stats: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: `path` is a NUL terminated string and `stats` a valid out pointer.
    if unsafe { libc::statfs(path.as_ptr(), &mut stats) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(stats)
}

/// Total and free bytes, inodes and the device of the volume that holds `path`, e.g. `/`.
pub fn get_info(path: &str) -> Result<Info> {
    let (stats, metadata) = statfs(path).and_then(|stats| std::fs::metadata(path).map(|metadata| (stats, metadata)))?;
    Info::from_statfs(&stats, metadata.dev(), path)
}

/// Whether `disk_path` is on the same device as `root_disk`, i.e. on the root disk when `root_disk` is `/`.
pub fn is_root_disk(disk_path: &str, root_disk: &str) -> Result<bool> {
    Ok(std::fs::metadata(disk_path)?.dev() == std::fs::metadata(root_disk)?.dev())
}

#[cfg(test)]
mod tests;
