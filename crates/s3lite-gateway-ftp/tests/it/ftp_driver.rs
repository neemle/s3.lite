//! The FTP storage backend (`libunftp`'s `StorageBackend`) answering file operations with S3 calls against the stub
//! endpoint, signed with the credentials of the logged-in user.
use crate::fixture::*;
use s3lite_gateway_ftp::cmd::{checkPasswd, ftpDriver, FtpUser, NewFTPDriver};
use tokio::io::AsyncReadExt;
use unftp_core::storage::{Error as StorageError, ErrorKind, Metadata, StorageBackend};

const CLIENT_HOST: &str = "203.0.113.9";

fn user(name: &str) -> FtpUser {
    FtpUser { name: name.into(), remote_ip: CLIENT_HOST.into() }
}

fn driver() -> ftpDriver {
    NewFTPDriver(fixture().gw())
}

// the message of the gateway error behind a storage error
fn reason(e: &StorageError) -> String {
    e.get_io_error().map(|e| e.to_string()).unwrap_or_default()
}

async fn read_all(mut r: Box<dyn tokio::io::AsyncRead + Send + Sync + Unpin>) -> Vec<u8> {
    let mut out = Vec::new();
    r.read_to_end(&mut out).await.expect("read");
    out
}

#[tokio::test]
async fn check_passwd_accepts_only_the_secret_of_a_known_user() {
    let gw = fixture().gw();
    assert!(checkPasswd(&gw, USER, SECRET).await.unwrap());
    assert!(!checkPasswd(&gw, USER, "wrong").await.unwrap());
    assert!(!checkPasswd(&gw, USER, "").await.unwrap());
    assert!(!checkPasswd(&gw, "nobody", SECRET).await.unwrap(), "unknown users are refused, not errors");
    assert!(!checkPasswd(&gw, USER, &format!("{SECRET}x")).await.unwrap(), "a longer password with the right prefix is wrong");
}

#[tokio::test]
async fn metadata_of_the_root_is_a_directory_without_any_s3_call() {
    let d = driver();
    // a temporary-credentials user cannot get an S3 client (see `unknown_and_temporary_users_get_no_s3_client`), so the
    // answer for "/" proves that no client is created for it
    let fi = d.metadata(&user(TEMP_USER), "/").await.unwrap();
    assert!(fi.is_dir());
    assert_eq!(fi.Name(), "/");
}

#[tokio::test]
async fn metadata_of_buckets_and_objects() {
    let d = driver();
    let f = fixture();
    let b = bucket("stat");
    f.stub.put(&b, "docs/a.txt", b"12345");
    let u = user(USER);

    let fi = d.metadata(&u, format!("/{b}")).await.unwrap();
    assert!(fi.is_dir());
    assert_eq!(fi.Name(), b);

    let missing = d.metadata(&u, format!("/{b}-missing")).await.err().expect("a missing bucket is an error");
    assert_eq!(missing.kind(), ErrorKind::PermanentFileNotAvailable, "{missing}");

    let obj = d.metadata(&u, format!("/{b}/docs/a.txt")).await.unwrap();
    assert!(obj.is_file());
    assert_eq!(obj.len(), 5);
    assert_eq!(obj.Name(), "docs/a.txt");
    assert_eq!(obj.ModTime().0.timestamp(), 1704164645, "Last-Modified of the stub: 2024-01-02T03:04:05Z");

    // a key that does not exist answers like a directory (what LIST does after STAT)
    let ghost = d.metadata(&u, format!("/{b}/docs/sub")).await.unwrap();
    assert!(ghost.is_dir());
}

#[tokio::test]
async fn list_lists_buckets_then_keys_and_prefixes() {
    let d = driver();
    let f = fixture();
    let b = bucket("list");
    f.stub.put(&b, "top.txt", b"t");
    f.stub.put(&b, "dir/inner.txt", b"i");
    let u = user(USER);

    let names: Vec<_> = d.list(&u, "/").await.unwrap().into_iter().map(|fi| (fi.path.to_string_lossy().to_string(), fi.metadata.is_dir())).collect();
    assert!(names.contains(&(b.clone(), true)), "{names:?}");

    let mut entries: Vec<_> = d.list(&u, format!("/{b}")).await.unwrap().into_iter().map(|fi| (fi.path.to_string_lossy().to_string(), fi.metadata.is_dir(), fi.metadata.len())).collect();
    entries.sort();
    assert_eq!(entries, [("dir".to_string(), true, 0), ("top.txt".to_string(), false, 1)]);

    let inner: Vec<_> = d.list(&u, format!("/{b}/dir")).await.unwrap().into_iter().map(|fi| fi.path.to_string_lossy().to_string()).collect();
    assert_eq!(inner, ["inner.txt"]);
}

#[tokio::test]
async fn listing_a_file_lists_that_file() {
    let d = driver();
    let f = fixture();
    let b = bucket("single");
    f.stub.put(&b, "one.txt", b"abc");
    let one = d.list(&user(USER), format!("/{b}/one.txt")).await.unwrap();
    assert_eq!(one.len(), 1);
    assert_eq!((one[0].path.to_string_lossy().to_string(), one[0].metadata.len()), ("one.txt".to_string(), 3));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_streams_the_object_from_the_requested_offset() {
    let d = driver();
    let f = fixture();
    let b = bucket("get");
    f.stub.put(&b, "hello.txt", b"hello gateway");
    let u = user(USER);

    let rc = d.get(&u, format!("/{b}/hello.txt"), 0).await.unwrap();
    assert_eq!(read_all(rc).await, b"hello gateway");

    let rc = d.get(&u, format!("/{b}/hello.txt"), 6).await.unwrap();
    assert_eq!(read_all(rc).await, b"gateway");

    assert!(d.get(&u, format!("/{b}/absent"), 0).await.is_err());
    assert_eq!(reason(&d.get(&u, "/", 0).await.err().unwrap()), "bucket name cannot be empty");
}

#[tokio::test]
async fn put_stores_the_stream_and_refuses_append() {
    let d = driver();
    let f = fixture();
    let b = bucket("put");
    f.stub.put(&b, ".keep", b"");
    let u = user(USER);

    let body = b"uploaded through ftp".to_vec();
    let n = d.put(&u, std::io::Cursor::new(body.clone()), format!("/{b}/up.txt"), 0).await.unwrap();
    assert_eq!(n, body.len() as u64);
    assert_eq!(f.stub.get(&b, "up.txt").as_deref(), Some(&body[..]));

    let append = d.put(&u, std::io::Cursor::new(vec![1u8]), format!("/{b}/up.txt"), 5).await.unwrap_err();
    assert_eq!(append.kind(), ErrorKind::CommandNotImplemented, "an append is NotImplemented, got {append}");
    assert_eq!(f.stub.get(&b, "up.txt").as_deref(), Some(&body[..]), "an append is refused before anything is sent");

    let nobucket = d.put(&u, std::io::Cursor::new(vec![]), "/", 0).await.expect_err("no bucket");
    assert_eq!(reason(&nobucket), "bucket name cannot be empty");
}

#[tokio::test]
async fn delete_make_and_rename() {
    let d = driver();
    let f = fixture();
    let b = bucket("dirs");
    let u = user(USER);

    d.mkd(&u, format!("/{b}")).await.unwrap();
    assert!(f.stub.has_bucket(&b));
    d.mkd(&u, format!("/{b}/photos/2024")).await.unwrap();
    assert!(f.stub.get(&b, "photos/2024/").is_some(), "a directory is an empty key ending with a slash");

    f.stub.put(&b, "photos/2024/a.jpg", b"jpg");
    d.del(&u, format!("/{b}/photos/2024/a.jpg")).await.unwrap();
    assert!(f.stub.get(&b, "photos/2024/a.jpg").is_none());

    f.stub.put(&b, "photos/x.jpg", b"1");
    f.stub.put(&b, "photos/y.jpg", b"2");
    d.rmd(&u, format!("/{b}/photos")).await.unwrap();
    assert!(f.stub.get(&b, "photos/x.jpg").is_none() && f.stub.get(&b, "photos/y.jpg").is_none());

    let rename = d.rename(&u, format!("/{b}/a"), format!("/{b}/b")).await.unwrap_err();
    assert_eq!(rename.kind(), ErrorKind::CommandNotImplemented, "rename is not implemented, got {rename}");

    assert_eq!(reason(&d.rmd(&u, "/").await.unwrap_err()), "deleting all buckets not allowed");
    assert_eq!(reason(&d.del(&u, "/").await.unwrap_err()), "bucket name cannot be empty");
    assert_eq!(reason(&d.mkd(&u, "/").await.unwrap_err()), "bucket name cannot be empty");
}

#[tokio::test]
async fn cwd_needs_a_directory() {
    let d = driver();
    let f = fixture();
    let b = bucket("cwd");
    f.stub.put(&b, "file.txt", b"x");
    let u = user(USER);
    d.cwd(&u, "/").await.unwrap();
    d.cwd(&u, format!("/{b}")).await.unwrap();
    assert_eq!(d.cwd(&u, format!("/{b}/file.txt")).await.unwrap_err().kind(), ErrorKind::PermanentDirectoryNotAvailable);
    assert!(d.cwd(&u, format!("/{b}-missing")).await.is_err());
}

#[tokio::test]
async fn s3_calls_are_signed_for_the_login_user() {
    let d = driver();
    let f = fixture();
    let b = bucket("who");
    f.stub.put(&b, "k", b"v");
    d.metadata(&user(USER), format!("/{b}/k")).await.unwrap();
    let seen = f.stub.requests_for(&b);
    assert!(!seen.is_empty());
    for s in &seen {
        assert_eq!(s.access_key, USER, "{s:?}");
    }
    // BUG, pinned (found while extracting the gateway): `s3lite-s3client` ignores `Options.Transport`, so the
    // `forwardForTransport` wrapper that should add `X-Forwarded-For: <ftp client>` never runs and the server sees every
    // FTP request as coming from 127.0.0.1 (audit / trace source IP, IP based policy conditions). When the client honours
    // the transport this assertion flips to `forwarded_for == CLIENT_HOST`.
    for s in &seen {
        assert_eq!(s.forwarded_for, "", "{s:?}");
    }
    let _ = CLIENT_HOST;
}

#[tokio::test]
async fn unknown_and_temporary_users_get_no_s3_client() {
    let d = driver();
    let f = fixture();
    let b = bucket("deny");
    f.stub.put(&b, "k", b"v");

    let nobody = d.metadata(&user("nobody"), format!("/{b}/k")).await.err().expect("unknown user");
    assert!(reason(&nobody).to_lowercase().contains("user"), "{nobody}");
    let temp = d.metadata(&user(TEMP_USER), format!("/{b}/k")).await.err().expect("temporary user");
    assert_eq!(reason(&temp), "Authentication failed, check your access credentials");
    assert!(f.stub.requests_for(&b).is_empty(), "no S3 request was made for either");
}

#[tokio::test]
async fn every_operation_is_traced_with_user_command_and_node() {
    let d = driver();
    let f = fixture();
    let b = bucket("trace");
    f.stub.put(&b, "k", b"v");
    d.metadata(&user(USER), format!("/{b}/k")).await.unwrap();
    let traces = f.traces.lock();
    let t = traces.iter().rev().find(|t| t.Path == format!("/{b}/k")).expect("a trace entry for the path");
    assert_eq!(t.FuncName, "STAT");
    assert_eq!(t.NodeName, "node-1");
    assert_eq!(t.Custom.get("user").map(String::as_str), Some(USER));
    assert_eq!(t.Custom.get("param").map(String::as_str), Some(&*format!("/{b}/k")));
    assert_eq!(t.Custom.get("login").map(String::as_str), Some("true"));
}
