//! The SFTP request handlers (`sftp::Handlers`) answering SFTP requests with S3 calls against the stub endpoint.
use crate::fixture::*;
use s3lite_gateway_ftp::cmd::NewSFTPDriver;
use s3lite_gostd::vendor::sftp::{Handlers, ListerAt, ReaderAt, Request, WriterAt};
use s3lite_gostd::vendor::ssh::Permissions;
use s3lite_types::cmd::NotImplemented;
use std::collections::HashMap;
use std::sync::Arc;

const READ: u32 = 0x1;
const WRITE: u32 = 0x2;
const CREAT: u32 = 0x8;
const TRUNC: u32 = 0x10;

fn handlers_for(access: &str, secret: &str, token: &str) -> Handlers {
    let gw = fixture().gw();
    let mut opts = HashMap::from([("AccessKey".to_string(), access.to_string()), ("SecretKey".to_string(), secret.to_string())]);
    if !token.is_empty() {
        opts.insert("SessionToken".to_string(), token.to_string());
    }
    NewSFTPDriver(gw, Arc::new(Permissions { CriticalOptions: opts, Extensions: HashMap::new(), ..Default::default() }), "198.51.100.7")
}

fn alice() -> Handlers {
    handlers_for(USER, SECRET, "")
}

fn req(method: &str, path: &str, flags: u32) -> Request {
    let mut r = Request::new(method, path);
    r.Flags = flags;
    r
}

fn list_all(l: &dyn ListerAt) -> Vec<(String, bool, i64)> {
    let mut buf: Vec<Arc<s3lite_gostd::vendor::sftp::FileInfo>> = vec![Arc::new(s3lite_gostd::vendor::sftp::FileInfo::new("", 0, Default::default(), Default::default(), false)); 64];
    let (n, _) = l.ListAt(&mut buf, 0);
    buf[..n].iter().map(|f| (f.name.clone(), f.is_dir, f.size)).collect()
}

#[tokio::test]
async fn list_shows_buckets_then_keys_and_folders() {
    let h = alice();
    let f = fixture();
    let b = bucket("sl");
    f.stub.put(&b, "top.txt", b"t");
    f.stub.put(&b, "dir/inner.txt", b"ii");

    let root = list_all(&*h.FileList.Filelist(&req("List", "/", 0)).await.unwrap());
    assert!(root.contains(&(b.clone(), true, 0)), "{root:?}");

    let mut in_bucket = list_all(&*h.FileList.Filelist(&req("List", &format!("/{b}"), 0)).await.unwrap());
    in_bucket.sort();
    assert_eq!(in_bucket, [("dir".to_string(), true, 0), ("top.txt".to_string(), false, 1)]);

    let inner = list_all(&*h.FileList.Filelist(&req("List", &format!("/{b}/dir"), 0)).await.unwrap());
    assert_eq!(inner, [("inner.txt".to_string(), false, 2)]);
}

#[tokio::test]
async fn stat_answers_for_root_bucket_object_and_missing_key() {
    let h = alice();
    let f = fixture();
    let b = bucket("ss");
    f.stub.put(&b, "k.bin", b"12345678");

    let root = list_all(&*h.FileList.Filelist(&req("Stat", "/", 0)).await.unwrap());
    assert_eq!(root, [("/".to_string(), true, 0)]);
    let bk = list_all(&*h.FileList.Filelist(&req("Stat", &format!("/{b}"), 0)).await.unwrap());
    assert_eq!(bk, [(b.clone(), true, 0)]);
    let obj = list_all(&*h.FileList.Filelist(&req("Stat", &format!("/{b}/k.bin"), 0)).await.unwrap());
    assert_eq!(obj, [("k.bin".to_string(), false, 8)]);
    let ghost = list_all(&*h.FileList.Filelist(&req("Stat", &format!("/{b}/nothing"), 0)).await.unwrap());
    assert_eq!(ghost, [("nothing".to_string(), true, 0)], "a missing key is reported as a directory so that LIST can follow");

    let nobucket = h.FileList.Filelist(&req("Stat", &format!("/{b}-absent"), 0)).await.err().expect("error");
    assert!(s3lite_errkit::has_io_kind(&nobucket, std::io::ErrorKind::NotFound), "{nobucket}");
    assert!(h.FileList.Filelist(&req("Readlink", "/x", 0)).await.is_err(), "other methods are not implemented");
}

#[tokio::test]
async fn read_returns_the_object_bytes_at_any_offset() {
    let h = alice();
    let f = fixture();
    let b = bucket("sr");
    let data: Vec<u8> = (0..200u32).map(|i| (i % 251) as u8).collect();
    f.stub.put(&b, "blob", &data);

    let r = h.FileGet.Fileread(&req("Get", &format!("/{b}/blob"), READ)).await.unwrap();
    let mut buf = vec![0u8; 50];
    assert_eq!(r.ReadAt(&mut buf, 0).await.unwrap(), 50);
    assert_eq!(buf, data[..50]);
    assert_eq!(r.ReadAt(&mut buf, 180).await.unwrap(), 20, "a read crossing the end is short");
    assert_eq!(&buf[..20], &data[180..]);
    assert_eq!(r.ReadAt(&mut buf, 400).await.unwrap(), 0, "a read past the end returns nothing");
    r.Close().await.unwrap();
}

#[tokio::test]
async fn read_requires_the_read_flag_and_a_bucket() {
    let h = alice();
    let no_flag = h.FileGet.Fileread(&req("Get", "/b/k", 0)).await.err().expect("error");
    assert!(no_flag.to_string().to_lowercase().contains("invalid"), "{no_flag}");
    let no_bucket = h.FileGet.Fileread(&req("Get", "/", READ)).await.err().expect("error");
    assert_eq!(no_bucket.to_string(), "bucket name cannot be empty");
    let missing = h.FileGet.Fileread(&req("Get", "/no-such-bucket-zz/k", READ)).await.err().expect("error");
    assert!(!missing.to_string().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn write_assembles_out_of_order_blocks_into_one_object() {
    let h = alice();
    let f = fixture();
    let b = bucket("sw");
    f.stub.put(&b, ".keep", b"");

    let w: Arc<dyn WriterAt> = h.FilePut.Filewrite(&req("Put", &format!("/{b}/up.bin"), WRITE | CREAT | TRUNC)).await.unwrap();
    let w2 = w.clone();
    let res = tokio::task::spawn_blocking(move || {
        // blocks arrive out of order: 5.., then 0..5, then 10..
        assert_eq!(w2.WriteAt(b"world", 5).unwrap(), 5);
        assert_eq!(w2.WriteAt(b"hello", 0).unwrap(), 5);
        assert_eq!(w2.WriteAt(b"!", 10).unwrap(), 1);
        w2.Close()
    })
    .await
    .unwrap();
    res.unwrap();
    assert_eq!(f.stub.get(&b, "up.bin").as_deref(), Some(&b"helloworld!"[..]), "requests: {:?}", f.stub.requests_for(&b));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn closing_with_a_gap_fails_and_a_far_offset_is_refused() {
    let h = alice();
    let f = fixture();
    let b = bucket("sg");
    f.stub.put(&b, ".keep", b"");
    let w: Arc<dyn WriterAt> = h.FilePut.Filewrite(&req("Put", &format!("/{b}/gap.bin"), WRITE | CREAT)).await.unwrap();
    let w2 = w.clone();
    let (far, closed) = tokio::task::spawn_blocking(move || {
        let far = w2.WriteAt(b"x", 200 * 1024 * 1024).err().map(|e| e.to_string());
        w2.WriteAt(b"later", 100).unwrap(); // buffered, the bytes before it never arrive
        (far, w2.Close())
    })
    .await
    .unwrap();
    assert!(far.expect("refused").contains("too far ahead"));
    assert_eq!(closed.unwrap_err().to_string(), "some file segments were not flushed from the queue");
}

#[tokio::test]
async fn write_needs_the_write_flag_a_bucket_and_an_existing_bucket() {
    let h = alice();
    assert!(h.FilePut.Filewrite(&req("Put", "/b/k", READ)).await.err().expect("error").to_string().to_lowercase().contains("invalid"));
    assert_eq!(h.FilePut.Filewrite(&req("Put", "/", WRITE)).await.err().expect("error").to_string(), "bucket name cannot be empty");
    let missing = h.FilePut.Filewrite(&req("Put", "/no-such-bucket-zz/k", WRITE)).await.err().expect("error");
    assert!(s3lite_errkit::has_io_kind(&missing, std::io::ErrorKind::NotFound), "{missing}");
}

#[tokio::test]
async fn commands_make_remove_and_refuse() {
    let h = alice();
    let f = fixture();
    let b = bucket("sc");

    h.FileCmd.Filecmd(&req("Mkdir", &format!("/{b}"), 0)).await.unwrap();
    assert!(f.stub.has_bucket(&b));
    h.FileCmd.Filecmd(&req("Mkdir", &format!("/{b}/a/b"), 0)).await.unwrap();
    assert!(f.stub.get(&b, "a/b/").is_some());

    f.stub.put(&b, "a/x.txt", b"x");
    h.FileCmd.Filecmd(&req("Remove", &format!("/{b}/a/x.txt"), 0)).await.unwrap();
    assert!(f.stub.get(&b, "a/x.txt").is_none());

    f.stub.put(&b, "a/y.txt", b"y");
    h.FileCmd.Filecmd(&req("Rmdir", &format!("/{b}/a"), 0)).await.unwrap();
    assert!(f.stub.get(&b, "a/y.txt").is_none() && f.stub.get(&b, "a/b/").is_none());

    for m in ["Setstat", "Rename", "Link", "Symlink"] {
        let e = h.FileCmd.Filecmd(&req(m, &format!("/{b}/a"), 0)).await.unwrap_err();
        assert!(!e.to_string().is_empty(), "{m}");
    }
    let bogus = h.FileCmd.Filecmd(&req("Bogus", "/x", 0)).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, NotImplemented>(&bogus).is_some(), "an unknown method is NotImplemented, got {bogus}");
    assert_eq!(h.FileCmd.Filecmd(&req("Rmdir", "/", 0)).await.unwrap_err().to_string(), "deleting all buckets not allowed");
    assert_eq!(h.FileCmd.Filecmd(&req("Remove", "/", 0)).await.unwrap_err().to_string(), "bucket name cannot be empty");
    assert_eq!(h.FileCmd.Filecmd(&req("Mkdir", "/", 0)).await.unwrap_err().to_string(), "bucket name cannot be empty");
}

#[tokio::test]
async fn requests_are_signed_with_the_session_credentials() {
    let f = fixture();
    let b = bucket("sf");
    f.stub.put(&b, "k", b"v");
    let h = handlers_for("svc-key", "svc-secret", "tok-123");
    h.FileList.Filelist(&req("Stat", &format!("/{b}/k"), 0)).await.unwrap();
    let seen = f.stub.requests_for(&b);
    assert!(!seen.is_empty());
    for s in &seen {
        assert_eq!(s.access_key, "svc-key", "{s:?}");
        assert_eq!(s.session_token, "tok-123", "{s:?}");
        // BUG, pinned: `s3lite-s3client` ignores `Options.Transport`, so the X-Forwarded-For wrapper of the gateway never
        // runs (see tests/it/ftp_driver.rs); this flips to "198.51.100.7" once the client honours the transport.
        assert_eq!(s.forwarded_for, "", "{s:?}");
    }
}

#[tokio::test]
async fn sftp_calls_are_traced_with_the_user() {
    let f = fixture();
    let b = bucket("st");
    f.stub.put(&b, "k", b"v");
    alice().FileList.Filelist(&req("Stat", &format!("/{b}/k"), 0)).await.unwrap();
    let traces = f.traces.lock();
    let t = traces.iter().rev().find(|t| t.Path == format!("/{b}/k") && t.FuncName == "Stat").expect("trace entry");
    assert_eq!(t.NodeName, "node-1");
    assert_eq!(t.Custom.get("user").map(String::as_str), Some(USER));
    assert_eq!(t.Custom.get("cmd").map(String::as_str), Some("Stat"));
    assert!(t.Error.is_empty());
}
