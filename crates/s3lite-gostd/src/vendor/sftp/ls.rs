//! File attribute encoding (attrs.go / packet.go marshalFileInfo) and the `ls -l` long name (ls_formatting.go runLs)
//! of pkg/sftp, for the [`FileInfo`] values a FileLister hands out.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;
use s3lite_sysio::fsmode::FileMode;
use s3lite_time::Timestamp;

pub const ATTR_SIZE: u32 = 0x1;
pub const ATTR_UIDGID: u32 = 0x2;
pub const ATTR_PERMISSIONS: u32 = 0x4;
pub const ATTR_ACMODTIME: u32 = 0x8;
pub const ATTR_EXTENDED: u32 = 0x8000_0000;

const S_IFDIR: u32 = 0x4000;
const S_IFREG: u32 = 0x8000;
const S_IFLNK: u32 = 0xA000;
const S_IFIFO: u32 = 0x1000;
const S_IFCHR: u32 = 0x2000;
const S_IFBLK: u32 = 0x6000;
const S_IFSOCK: u32 = 0xC000;

/// fromFileMode converts a Go os.FileMode into the SFTP (POSIX st_mode) representation.
pub fn fromFileMode(mode: FileMode) -> u32 {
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
    if m & FileMode::SETUID.0 != 0 {
        r |= 0o4000;
    }
    if m & FileMode::SETGID.0 != 0 {
        r |= 0o2000;
    }
    if m & FileMode::STICKY.0 != 0 {
        r |= 0o1000;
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
    for (bit, pos, on, off) in [
        (0o4000u32, 3usize, b's', b'S'),
        (0o2000, 6, b's', b'S'),
        (0o1000, 9, b't', b'T'),
    ] {
        if m & bit != 0 {
            buf[pos] = if buf[pos] == b'x' { on } else { off };
        }
    }
}

/// modeString renders an SFTP mode like `drwxr-xr-x` (sshfx.FileMode.String).
pub fn modeString(m: u32) -> String {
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

/// marshalFileInfo - flags, then size, permissions and the access / modification time (no uid/gid: Sys() is nil).
pub fn marshalFileInfo(fi: &FileInfo) -> Vec<u8> {
    let mtime = GoTime::Unix(&fi.mod_time) as u32;
    let flags = ATTR_SIZE | ATTR_PERMISSIONS | ATTR_ACMODTIME;
    let mut b = Vec::with_capacity(24);
    b.extend_from_slice(&flags.to_be_bytes());
    b.extend_from_slice(&(fi.size as u64).to_be_bytes());
    b.extend_from_slice(&fromFileMode(fi.mode).to_be_bytes());
    b.extend_from_slice(&mtime.to_be_bytes());
    b.extend_from_slice(&mtime.to_be_bytes());
    b
}

/// the attributes of an empty file stat: no flags set
pub fn emptyFileStat() -> Vec<u8> {
    vec![0, 0, 0, 0]
}

// time.Now().AddDate(0, -6, 0)
fn six_months_ago() -> Timestamp {
    GoTime::AddDate(&Timestamp::from(SystemTime::now()), 0, -6, 0)
}

/// runLs - the `ls -l` style long name of a directory entry
pub fn runLs(fi: &FileInfo) -> String {
    let mtime = fi.mod_time;
    let date = GoTime::Format(&mtime, "Jan 2");
    let year_or_time = if GoTime::Before(&mtime, six_months_ago()) {
        GoTime::Format(&mtime, "2006")
    } else {
        GoTime::Format(&mtime, "15:04")
    };
    let perms = modeString(fromFileMode(fi.mode));
    format!(
        "{} {:>4} {:<8} {:<8} {:>8} {} {:>5} {}",
        perms,
        1,
        "0",
        "0",
        fi.size,
        date,
        year_or_time,
        fi.name.clone()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_strings_match_pkg_sftp() {
        assert_eq!(modeString(fromFileMode(FileMode::DIR)), "d---------");
        assert_eq!(modeString(fromFileMode(FileMode::PERM)), "-rwxrwxrwx");
        assert_eq!(fromFileMode(FileMode::DIR), 0x4000);
        assert_eq!(fromFileMode(FileMode::PERM), 0x81ff);
        assert_eq!(modeString(0x4000 | 0o4755), "drwsr-xr-x");
        assert_eq!(modeString(0x8000 | 0o1644), "-rw-r--r-T");
    }

    #[test]
    fn attrs_have_size_perm_and_times() {
        let fi = FileInfo::new("a", 5, FileMode::PERM, Timestamp::default(), false);
        let a = marshalFileInfo(&fi);
        assert_eq!(a.len(), 4 + 8 + 4 + 8);
        assert_eq!(&a[..4], &[0, 0, 0, 0x0d]);
        assert_eq!(&a[4..12], &5u64.to_be_bytes());
    }
}
