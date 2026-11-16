//! The entries an SFTP backend hands out and how they look on the wire: the POSIX mode of an entry, the SSH_FXP_ATTRS
//! attributes (size, permissions and the modification time, no owner: the objects have none) and the `ls -l` style long
//! name of a directory listing.
use russh_sftp::protocol::{File, FileAttributes};
use s3lite_sysio::fsmode::FileMode;
use s3lite_time::Timestamp;
use std::time::SystemTime;

/// One directory entry or stat answer of the backend.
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

const S_IFDIR: u32 = 0x4000;
const S_IFREG: u32 = 0x8000;
const S_IFLNK: u32 = 0xA000;
const S_IFIFO: u32 = 0x1000;
const S_IFCHR: u32 = 0x2000;
const S_IFBLK: u32 = 0x6000;
const S_IFSOCK: u32 = 0xC000;

/// The POSIX `st_mode` of a Go style file mode.
pub fn posix_mode(mode: FileMode) -> u32 {
    let m = mode.0;
    let mut ret = m & FileMode::PERM.0;
    ret |= match m & FileMode::TYPE.0 {
        t if t == FileMode::DEVICE.0 | FileMode::CHAR_DEVICE.0 => S_IFCHR,
        t if t == FileMode::DEVICE.0 => S_IFBLK,
        t if t == FileMode::DIR.0 => S_IFDIR,
        t if t == FileMode::NAMED_PIPE.0 => S_IFIFO,
        t if t == FileMode::SYMLINK.0 => S_IFLNK,
        0 => S_IFREG,
        t if t == FileMode::SOCKET.0 => S_IFSOCK,
        _ => 0,
    };
    ret | special_bits(m)
}

fn special_bits(m: u32) -> u32 {
    let mut r = 0;
    for (go, posix) in [(FileMode::SETUID.0, 0o4000), (FileMode::SETGID.0, 0o2000), (FileMode::STICKY.0, 0o1000)] {
        if m & go != 0 {
            r |= posix;
        }
    }
    r
}

fn type_char(m: u32) -> u8 {
    match m & 0xF000 {
        S_IFREG => b'-',
        S_IFDIR => b'd',
        S_IFLNK => b'l',
        S_IFBLK => b'b',
        S_IFCHR => b'c',
        S_IFIFO => b'p',
        S_IFSOCK => b's',
        _ => b'?',
    }
}

// the setuid / setgid / sticky letters replace the matching execute position
fn mark_special(buf: &mut [u8; 10], m: u32) {
    for (bit, pos, on, off) in [(0o4000u32, 3usize, b's', b'S'), (0o2000, 6, b's', b'S'), (0o1000, 9, b't', b'T')] {
        if m & bit != 0 {
            buf[pos] = if buf[pos] == b'x' { on } else { off };
        }
    }
}

/// A POSIX mode like `drwxr-xr-x`.
pub fn mode_string(m: u32) -> String {
    let mut buf = [b'-'; 10];
    buf[0] = type_char(m);
    for (i, c) in b"rwxrwxrwx".iter().enumerate() {
        if m & (1 << (8 - i)) != 0 {
            buf[i + 1] = *c;
        }
    }
    mark_special(&mut buf, m);
    String::from_utf8_lossy(&buf).into_owned()
}

/// The attributes of an entry: size, permissions, and the modification time as access and modification time.
pub fn attributes(fi: &FileInfo) -> FileAttributes {
    let mtime = fi.mod_time.unix() as u32;
    FileAttributes {
        size: Some(fi.size as u64),
        permissions: Some(posix_mode(fi.mode)),
        atime: Some(mtime),
        mtime: Some(mtime),
        ..Default::default()
    }
}

// time.Now().AddDate(0, -6, 0)
fn six_months_ago() -> Timestamp {
    Timestamp::from(SystemTime::now()).add_date(0, -6, 0)
}

/// The `ls -l` style long name of a directory entry (the clients that show the server's listing print it as it is).
pub fn long_name(fi: &FileInfo) -> String {
    let mtime = fi.mod_time;
    let date = mtime.format("%b %-d").to_string();
    let year_or_time = if mtime.is_before(six_months_ago()) { mtime.format("%Y").to_string() } else { mtime.format("%H:%M").to_string() };
    let perms = mode_string(posix_mode(fi.mode));
    format!("{} {:>4} {:<8} {:<8} {:>8} {} {:>5} {}", perms, 1, "0", "0", fi.size, date, year_or_time, fi.name)
}

/// A directory entry as the SSH_FXP_NAME packet carries it.
pub fn name_entry(fi: &FileInfo) -> File {
    File { filename: fi.name.clone(), longname: long_name(fi), attrs: attributes(fi) }
}

/// A name without attributes (REALPATH, READLINK): the name doubles as the long name.
pub fn bare_name(name: String) -> File {
    File { filename: name.clone(), longname: name, attrs: FileAttributes::empty() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_strings_match_pkg_sftp() {
        assert_eq!(mode_string(posix_mode(FileMode::DIR)), "d---------");
        assert_eq!(mode_string(posix_mode(FileMode::PERM)), "-rwxrwxrwx");
        assert_eq!(posix_mode(FileMode::DIR), 0x4000);
        assert_eq!(posix_mode(FileMode::PERM), 0x81ff);
        assert_eq!(mode_string(0x4000 | 0o4755), "drwsr-xr-x");
        assert_eq!(mode_string(0x8000 | 0o1644), "-rw-r--r-T");
    }

    #[test]
    fn attrs_have_size_perm_and_times() {
        let fi = FileInfo::new("a", 5, FileMode::PERM, Timestamp::default(), false);
        let a = attributes(&fi);
        assert_eq!((a.size, a.permissions, a.uid), (Some(5), Some(0x81ff), None));
        assert_eq!(a.atime, a.mtime);
    }
}
