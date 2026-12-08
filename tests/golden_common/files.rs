//! Shared helpers for the golden-corpus tests (DOS-83 M2.1): locating the reference fixtures that
//! ship in the reference tree, extracting the .tgz / .zip / .zst / .gz archives into a temp dir and
//! walking trees.
#![allow(dead_code)]

use std::io::Read;
use std::path::{Path, PathBuf};

/// reference_src returns the directory that carries the reference-produced golden fixtures (copied from the reference
/// source).
// The fixtures live in the root package; a workspace member (crates/<name>) that shares this module finds them two levels up.
fn fixtures_root() -> PathBuf {
    let path_buf = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    if path_buf.join("tests").join("fixtures").exists() { path_buf } else { path_buf.join("..").join("..") }
}

pub fn reference_src() -> PathBuf {
    fixtures_root().join("tests").join("fixtures").join("reference_golden")
}

pub fn testdata(name: &str) -> PathBuf {
    reference_src().join("cmd").join("testdata").join(name)
}

pub fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap_or_else(|error| panic!("read {}: {}", path.display(), error))
}

/// TempDir is a self-cleaning scratch directory (extracted fixtures are untrusted input: they
/// are only ever read, never executed).
pub struct TempDir(pub PathBuf);

impl TempDir {
    /// A fresh directory that no other `TempDir` of this process (or of a concurrent test process) shares: the name
    /// carries the process id and a process-wide counter, so tests running in parallel threads that use the same `tag`
    /// (one `extract()` helper called from several tests) can never delete each other's extracted drives.
    pub fn new(tag: &str) -> TempDir {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let base = std::env::temp_dir().join(format!("s3lite-golden-{}-{}-{}", tag, std::process::id(), n));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        TempDir(base)
    }
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn gunzip(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(data).read_to_end(&mut out).expect("gunzip");
    out
}

pub fn unzstd(data: &[u8]) -> Vec<u8> {
    zstd::stream::decode_all(data).expect("zstd")
}

fn octal(bytes: &[u8]) -> u64 {
    let take_while: String = bytes.iter().take_while(|byte| **byte != 0 && **byte != b' ').map(|byte| *byte as char).collect();
    u64::from_str_radix(take_while.trim(), 8).unwrap_or(0)
}

fn cstr(bytes: &[u8]) -> String {
    String::from_utf8_lossy(&bytes[..bytes.iter().position(|utf8_lossy| *utf8_lossy == 0).unwrap_or(bytes.len())]).into_owned()
}

/// The `path=` value of a pax extended header ("len key=value\n" records), if it has one.
fn pax_path(data: &[u8]) -> Option<String> {
    let mut path = None;
    for rec in String::from_utf8_lossy(data).split('\n') {
        if let Some(i) = rec.find("path=") {
            path = Some(rec[i + 5..].to_string());
        }
    }
    path
}

/// Handles the entries that only carry a name for the next entry (GNU long name, pax header, pax global header).
/// Returns true when the entry was such a header.
fn apply_name_header(typ: u8, data: &[u8], long_name: &mut Option<String>) -> bool {
    match typ {
        b'L' => {
            *long_name = Some(cstr(data));
            true
        }
        b'x' => {
            if let Some(path) = pax_path(data) {
                *long_name = Some(path);
            }
            true
        }
        b'g' => true,
        _ => false,
    }
}

/// The normalized entry name, or `None` for names that are empty or would escape the target directory.
fn entry_name(long_name: Option<String>, header: &[u8]) -> Option<String> {
    let mut name = long_name.unwrap_or_else(|| {
        let prefix = cstr(&header[345..500]);
        let n = cstr(&header[0..100]);
        if prefix.is_empty() { n } else { format!("{prefix}/{n}") }
    });
    while name.starts_with("./") {
        name = name[2..].to_string();
    }
    if name.is_empty() || name.contains("..") || name.starts_with('/') {
        return None;
    }
    Some(name)
}

fn extract_entry(directory: &Path, typ: u8, name: &str, data: &[u8], files: &mut Vec<String>) {
    let dest = directory.join(name);
    match typ {
        b'5' => {
            std::fs::create_dir_all(&dest).unwrap();
        }
        b'0' | 0 => {
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&dest, data).unwrap();
            files.push(name.trim_end_matches('/').to_string());
        }
        _ => {}
    }
}

/// untar extracts a ustar/GNU/pax tar stream into dir. Returns the extracted regular files
/// (relative paths, '/' separated). Entries that would escape dir are refused.
pub fn untar(tar: &[u8], directory: &Path) -> Vec<String> {
    let mut files = Vec::new();
    let mut off = 0usize;
    let mut long_name: Option<String> = None;
    while off + 512 <= tar.len() {
        let test_tar = &tar[off..off + 512];
        if test_tar.iter().all(|byte| *byte == 0) {
            break;
        }
        let size = octal(&test_tar[124..136]) as usize;
        let typ = test_tar[156];
        let data = &tar[off + 512..(off + 512 + size).min(tar.len())];
        off += 512 + size.div_ceil(512) * 512;
        if apply_name_header(typ, data, &mut long_name) {
            continue;
        }
        let Some(name) = entry_name(long_name.take(), test_tar) else { continue };
        extract_entry(directory, typ, &name, data, &mut files);
    }
    files
}

/// Little-endian reads over the bytes of a zip archive.
struct ZipBytes<'a> {
    zip: &'a [u8],
}

/// One central-directory entry: name, compression method, compressed bytes and the offset of the next entry.
struct ZipEntry<'a> {
    name: String,
    method: usize,
    raw: &'a [u8],
    next: usize,
}

impl<'a> ZipBytes<'a> {
    fn le16(&self, offset: usize) -> usize {
        u16::from_le_bytes([self.zip[offset], self.zip[offset + 1]]) as usize
    }

    fn le32(&self, offset: usize) -> usize {
        u32::from_le_bytes([self.zip[offset], self.zip[offset + 1], self.zip[offset + 2], self.zip[offset + 3]]) as usize
    }

    /// Offset of the end-of-central-directory record.
    fn find_eocd(&self) -> usize {
        let mut eocd = self.zip.len() - 22;
        while self.le32(eocd) != 0x06054b50 {
            eocd -= 1;
        }
        eocd
    }

    fn entry(&self, cd: usize) -> ZipEntry<'a> {
        assert_eq!(self.le32(cd), 0x02014b50, "central directory entry");
        let method = self.le16(cd + 10);
        let csize = self.le32(cd + 20);
        let nlen = self.le16(cd + 28);
        let elen = self.le16(cd + 30);
        let clen = self.le16(cd + 32);
        let lho = self.le32(cd + 42);
        let zip: &'a [u8] = self.zip;
        let name = String::from_utf8_lossy(&zip[cd + 46..cd + 46 + nlen]).into_owned();
        let lnlen = self.le16(lho + 26);
        let lelen = self.le16(lho + 28);
        let start = lho + 30 + lnlen + lelen;
        let raw = &zip[start..start + csize];
        ZipEntry { name, method, raw, next: cd + 46 + nlen + elen + clen }
    }
}

fn inflate_entry(method: usize, raw: &[u8]) -> Vec<u8> {
    match method {
        0 => raw.to_vec(),
        8 => {
            let mut offset = Vec::new();
            flate2::read::DeflateDecoder::new(raw).read_to_end(&mut offset).expect("inflate");
            offset
        }
        zip_method => panic!("zip method {zip_method}"),
    }
}

/// unzip returns every file of a zip archive (stored or deflated), name -> content.
pub fn unzip(zip: &[u8]) -> Vec<(String, Vec<u8>)> {
    let archive = ZipBytes { zip };
    let eocd = archive.find_eocd();
    let n = archive.le16(eocd + 10);
    let mut cd = archive.le32(eocd + 16);
    let mut out = Vec::new();
    for _ in 0..n {
        let entry = archive.entry(cd);
        cd = entry.next;
        if entry.name.ends_with('/') {
            continue;
        }
        let data = inflate_entry(entry.method, entry.raw);
        out.push((entry.name, data));
    }
    out
}

/// walk lists every regular file under dir (relative '/' paths, sorted).
pub fn walk(directory: &Path) -> Vec<String> {
    fn rec(base: &Path, current: &Path, out: &mut Vec<String>) {
        let mut ents: Vec<_> = std::fs::read_dir(current).unwrap().map(|entry| entry.unwrap()).collect();
        ents.sort_by_key(std::fs::DirEntry::file_name);
        for entry in ents {
            let path = entry.path();
            if path.is_dir() {
                rec(base, &path, out);
            } else {
                out.push(path.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut out = Vec::new();
    rec(directory, directory, &mut out);
    out
}
