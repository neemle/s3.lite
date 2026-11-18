//! Shared helpers for the golden-corpus tests (DOS-83 M2.1): locating the Go fixtures that ship in
//! go-src, extracting the .tgz / .zip / .zst / .gz archives into a temp dir and walking trees.
#![allow(dead_code)]

use std::io::Read;
use std::path::{Path, PathBuf};

/// go_src returns the directory that carries the Go-produced golden fixtures (copied from the reference source).
// The fixtures live in the root package; a workspace member (crates/<name>) that shares this module finds them two levels up.
fn fixtures_root() -> PathBuf {
    let m = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    if m.join("tests").join("fixtures").exists() { m } else { m.join("..").join("..") }
}

pub fn go_src() -> PathBuf {
    fixtures_root().join("tests").join("fixtures").join("go_golden")
}

pub fn testdata(name: &str) -> PathBuf {
    go_src().join("cmd").join("testdata").join(name)
}

pub fn read(p: &Path) -> Vec<u8> {
    std::fs::read(p).unwrap_or_else(|e| panic!("read {}: {}", p.display(), e))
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
    let s: String = bytes.iter().take_while(|c| **c != 0 && **c != b' ').map(|c| *c as char).collect();
    u64::from_str_radix(s.trim(), 8).unwrap_or(0)
}

fn cstr(bytes: &[u8]) -> String {
    String::from_utf8_lossy(&bytes[..bytes.iter().position(|c| *c == 0).unwrap_or(bytes.len())]).into_owned()
}

/// untar extracts a ustar/GNU/pax tar stream into dir. Returns the extracted regular files
/// (relative paths, '/' separated). Entries that would escape dir are refused.
pub fn untar(tar: &[u8], directory: &Path) -> Vec<String> {
    let mut files = Vec::new();
    let mut off = 0usize;
    let mut long_name: Option<String> = None;
    while off + 512 <= tar.len() {
        let h = &tar[off..off + 512];
        if h.iter().all(|c| *c == 0) {
            break;
        }
        let size = octal(&h[124..136]) as usize;
        let typ = h[156];
        let data = &tar[off + 512..(off + 512 + size).min(tar.len())];
        off += 512 + size.div_ceil(512) * 512;
        match typ {
            b'L' => {
                long_name = Some(cstr(data));
                continue;
            }
            b'x' => {
                // pax extended header: "len key=value\n" records
                for rec in String::from_utf8_lossy(data).split('\n') {
                    if let Some(i) = rec.find("path=") {
                        long_name = Some(rec[i + 5..].to_string());
                    }
                }
                continue;
            }
            b'g' => continue,
            _ => {}
        }
        let mut name = long_name.take().unwrap_or_else(|| {
            let prefix = cstr(&h[345..500]);
            let n = cstr(&h[0..100]);
            if prefix.is_empty() { n } else { format!("{prefix}/{n}") }
        });
        while name.starts_with("./") {
            name = name[2..].to_string();
        }
        if name.is_empty() || name.contains("..") || name.starts_with('/') {
            continue;
        }
        let dest = directory.join(&name);
        match typ {
            b'5' => {
                std::fs::create_dir_all(&dest).unwrap();
            }
            b'0' | 0 => {
                if let Some(p) = dest.parent() {
                    std::fs::create_dir_all(p).unwrap();
                }
                std::fs::write(&dest, data).unwrap();
                files.push(name.trim_end_matches('/').to_string());
            }
            _ => {}
        }
    }
    files
}

/// unzip returns every file of a zip archive (stored or deflated), name -> content.
pub fn unzip(zip: &[u8]) -> Vec<(String, Vec<u8>)> {
    let le16 = |o: usize| u16::from_le_bytes([zip[o], zip[o + 1]]) as usize;
    let le32 = |o: usize| u32::from_le_bytes([zip[o], zip[o + 1], zip[o + 2], zip[o + 3]]) as usize;
    let mut eocd = zip.len() - 22;
    while le32(eocd) != 0x06054b50 {
        eocd -= 1;
    }
    let n = le16(eocd + 10);
    let mut cd = le32(eocd + 16);
    let mut out = Vec::new();
    for _ in 0..n {
        assert_eq!(le32(cd), 0x02014b50, "central directory entry");
        let method = le16(cd + 10);
        let csize = le32(cd + 20);
        let nlen = le16(cd + 28);
        let elen = le16(cd + 30);
        let clen = le16(cd + 32);
        let lho = le32(cd + 42);
        let name = String::from_utf8_lossy(&zip[cd + 46..cd + 46 + nlen]).into_owned();
        cd += 46 + nlen + elen + clen;
        let lnlen = le16(lho + 26);
        let lelen = le16(lho + 28);
        let start = lho + 30 + lnlen + lelen;
        let raw = &zip[start..start + csize];
        if name.ends_with('/') {
            continue;
        }
        let data = match method {
            0 => raw.to_vec(),
            8 => {
                let mut o = Vec::new();
                flate2::read::DeflateDecoder::new(raw).read_to_end(&mut o).expect("inflate");
                o
            }
            m => panic!("zip method {m}"),
        };
        out.push((name, data));
    }
    out
}

/// walk lists every regular file under dir (relative '/' paths, sorted).
pub fn walk(directory: &Path) -> Vec<String> {
    fn rec(base: &Path, current: &Path, out: &mut Vec<String>) {
        let mut ents: Vec<_> = std::fs::read_dir(current).unwrap().map(|e| e.unwrap()).collect();
        ents.sort_by_key(std::fs::DirEntry::file_name);
        for e in ents {
            let p = e.path();
            if p.is_dir() {
                rec(base, &p, out);
            } else {
                out.push(p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut out = Vec::new();
    rec(directory, directory, &mut out);
    out
}
