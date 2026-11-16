//! `untar` (snowball import): entry kinds, PAX records, small versus streamed entries, prefixes, gzip, errors.
#![allow(non_snake_case)]
use s3lite_ctx::Ctx;
use s3lite_services::cmd::*;
use std::io::{Cursor, Read, Write};
use std::sync::{Arc, Mutex};

type Seen = Arc<Mutex<Vec<(String, untarHeader, Vec<u8>)>>>;

fn collector(seen: &Seen, fail_on: Option<&'static str>) -> untarPutObjectFn {
    let seen = seen.clone();
    Arc::new(move |mut r: Box<dyn Read + Send>, h: untarHeader, name: String| {
        let seen = seen.clone();
        Box::pin(async move {
            let mut b = Vec::new();
            r.read_to_end(&mut b)?;
            if fail_on == Some(name.as_str()) {
                anyhow::bail!("rejected {}", name);
            }
            seen.lock().unwrap().push((name, h, b));
            Ok(())
        })
    })
}

fn file(b: &mut tar::Builder<Vec<u8>>, name: &str, data: &[u8], mtime: u64) {
    let mut h = tar::Header::new_gnu();
    h.set_size(data.len() as u64);
    h.set_mode(0o644);
    h.set_mtime(mtime);
    h.set_cksum();
    b.append_data(&mut h, name, data).unwrap();
}

fn archive() -> Vec<u8> {
    let mut b = tar::Builder::new(Vec::new());
    let mut d = tar::Header::new_gnu();
    d.set_entry_type(tar::EntryType::Directory);
    d.set_size(0);
    d.set_mode(0o755);
    d.set_cksum();
    b.append_data(&mut d, "dir/", &b""[..]).unwrap();
    file(&mut b, "dir/small.txt", b"hello", 1_600_000_000);
    let mut l = tar::Header::new_gnu();
    l.set_entry_type(tar::EntryType::Symlink);
    l.set_size(0);
    l.set_cksum();
    b.append_link(&mut l, "dir/link", "small.txt").unwrap();
    let big: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    file(&mut b, "big.bin", &big, 0);
    b.append_pax_extensions([("minio.versionId", &b"v1"[..]), ("mtime", &b"1700000000.5"[..])]).unwrap();
    file(&mut b, "pax.txt", b"p", 5);
    b.into_inner().unwrap()
}

async fn run(data: Vec<u8>, o: untarOptions, fail_on: Option<&'static str>) -> (anyhow::Result<()>, Seen) {
    let seen: Seen = Arc::default();
    let res = untar(&Ctx::background(), Box::new(Cursor::new(data)), collector(&seen, fail_on), o).await;
    (res, seen)
}

fn names(seen: &Seen) -> Vec<String> {
    let mut v: Vec<String> = seen.lock().unwrap().iter().map(|e| e.0.clone()).collect();
    v.sort();
    v
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn entries_small_streamed_dirs_and_symlinks() {
    let (res, seen) = run(archive(), untarOptions::default(), None).await;
    res.unwrap();
    assert_eq!(names(&seen), vec!["big.bin", "dir/", "dir/small.txt", "pax.txt"]);
    let all = seen.lock().unwrap();
    let big = all.iter().find(|e| e.0 == "big.bin").unwrap();
    assert_eq!(big.2.len(), 300_000);
    assert_eq!(big.2[251], 0);
    assert!(big.1.ModTime.timestamp_nanos_opt().unwrap() > 0, "zero mtime of a streamed entry becomes now");
    let small = all.iter().find(|e| e.0 == "dir/small.txt").unwrap();
    assert_eq!((small.2.as_slice(), small.1.Size, small.1.ModTime.unix()), (&b"hello"[..], 5, 1_600_000_000));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pax_records_and_mtime() {
    let (res, seen) = run(archive(), untarOptions::default(), None).await;
    res.unwrap();
    let all = seen.lock().unwrap();
    let pax = all.iter().find(|e| e.0 == "pax.txt").unwrap();
    assert_eq!(pax.1.PAXRecords.get("minio.versionId").map(String::as_str), Some("v1"));
    assert_eq!(pax.1.ModTime.unix(), 1_700_000_000);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn options_prefix_and_ignore_dirs() {
    let o = untarOptions { ignoreDirs: true, prefixAll: "pre".into(), ..Default::default() };
    let (res, seen) = run(archive(), o, None).await;
    res.unwrap();
    assert_eq!(names(&seen), vec!["pre/big.bin", "pre/dir/small.txt", "pre/pax.txt"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn gzip_input_is_detected() {
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(&archive()).unwrap();
    let (res, seen) = run(gz.finish().unwrap(), untarOptions::default(), None).await;
    res.unwrap();
    assert_eq!(names(&seen).len(), 4);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn put_error_stops_unless_ignored() {
    let (res, _) = run(archive(), untarOptions::default(), Some("big.bin")).await;
    assert!(res.unwrap_err().to_string().contains("rejected big.bin"));
    let o = untarOptions { ignoreErrs: true, ..Default::default() };
    let (res, seen) = run(archive(), o, Some("big.bin")).await;
    res.unwrap();
    assert_eq!(names(&seen), vec!["dir/", "dir/small.txt", "pax.txt"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn truncated_archive_reports_the_count() {
    let mut data = archive();
    data.truncate(1100);
    let (res, _) = run(data, untarOptions::default(), None).await;
    let msg = res.unwrap_err().to_string();
    assert!(msg.contains("tar file error") && msg.contains("successful object(s)"), "{msg}");
}
