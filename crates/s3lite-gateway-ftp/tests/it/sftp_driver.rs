//! The SFTP backend (`SftpBackend`) answering SFTP requests with S3 calls against the stub endpoint.
use crate::fixture::*;
use s3lite_gateway_ftp::cmd::sftp_session::{CmdKind, FileCmd, FileInfo, SftpBackend, SftpError, WriterAt};
use s3lite_gateway_ftp::cmd::{sftpDriver, NewSFTPDriver};
use s3lite_gateway_ftp::pkg::ssh_server::SessionCreds;
use std::sync::Arc;

fn driver_for(access: &str, secret: &str, token: &str) -> Arc<sftpDriver> {
    let creds = SessionCreds { access_key: access.into(), secret_key: secret.into(), session_token: token.into() };
    NewSFTPDriver(fixture().gw(), creds, "198.51.100.7")
}

fn alice() -> Arc<sftpDriver> {
    driver_for(USER, SECRET, "")
}

fn cmd(kind: CmdKind, path: &str) -> FileCmd {
    FileCmd { kind, path: path.into(), target: String::new() }
}

fn names(l: Vec<Arc<FileInfo>>) -> Vec<(String, bool, i64)> {
    l.iter().map(|f| (f.name.clone(), f.is_dir, f.size)).collect()
}

#[tokio::test]
async fn list_shows_buckets_then_keys_and_folders() {
    let h = alice();
    let f = fixture();
    let b = bucket("sl");
    f.stub.put(&b, "top.txt", b"t");
    f.stub.put(&b, "dir/inner.txt", b"ii");

    let root = names(h.file_list("/").await.unwrap());
    assert!(root.contains(&(b.clone(), true, 0)), "{root:?}");

    let mut in_bucket = names(h.file_list(&format!("/{b}")).await.unwrap());
    in_bucket.sort();
    assert_eq!(in_bucket, [("dir".to_string(), true, 0), ("top.txt".to_string(), false, 1)]);

    let inner = names(h.file_list(&format!("/{b}/dir")).await.unwrap());
    assert_eq!(inner, [("inner.txt".to_string(), false, 2)]);
}

#[tokio::test]
async fn stat_answers_for_root_bucket_object_and_missing_key() {
    let h = alice();
    let f = fixture();
    let b = bucket("ss");
    f.stub.put(&b, "k.bin", b"12345678");

    let root = names(vec![h.file_stat("/").await.unwrap()]);
    assert_eq!(root, [("/".to_string(), true, 0)]);
    let bk = names(vec![h.file_stat(&format!("/{b}")).await.unwrap()]);
    assert_eq!(bk, [(b.clone(), true, 0)]);
    let obj = names(vec![h.file_stat(&format!("/{b}/k.bin")).await.unwrap()]);
    assert_eq!(obj, [("k.bin".to_string(), false, 8)]);
    let ghost = names(vec![h.file_stat(&format!("/{b}/nothing")).await.unwrap()]);
    assert_eq!(ghost, [("nothing".to_string(), true, 0)], "a missing key is reported as a directory so that LIST can follow");

    let nobucket = h.file_stat(&format!("/{b}-absent")).await.err().expect("error");
    assert!(s3lite_errkit::has_io_kind(&nobucket, std::io::ErrorKind::NotFound), "{nobucket}");
}

#[tokio::test]
async fn read_returns_the_object_bytes_at_any_offset() {
    let h = alice();
    let f = fixture();
    let b = bucket("sr");
    let data: Vec<u8> = (0..200u32).map(|i| (i % 251) as u8).collect();
    f.stub.put(&b, "blob", &data);

    let r = h.file_read(&format!("/{b}/blob")).await.unwrap();
    let mut buf = vec![0u8; 50];
    assert_eq!(r.read_at(&mut buf, 0).await.unwrap(), 50);
    assert_eq!(buf, data[..50]);
    assert_eq!(r.read_at(&mut buf, 180).await.unwrap(), 20, "a read crossing the end is short");
    assert_eq!(&buf[..20], &data[180..]);
    assert_eq!(r.read_at(&mut buf, 400).await.unwrap(), 0, "a read past the end returns nothing");
    r.close().await.unwrap();
}

#[tokio::test]
async fn read_needs_a_bucket_and_an_existing_object() {
    let h = alice();
    let no_bucket = h.file_read("/").await.err().expect("error");
    assert_eq!(no_bucket.to_string(), "bucket name cannot be empty");
    let missing = h.file_read("/no-such-bucket-zz/k").await.err().expect("error");
    assert!(!missing.to_string().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn write_assembles_out_of_order_blocks_into_one_object() {
    let h = alice();
    let f = fixture();
    let b = bucket("sw");
    f.stub.put(&b, ".keep", b"");

    let w: Arc<dyn WriterAt> = h.file_write(&format!("/{b}/up.bin")).await.unwrap();
    let w2 = w.clone();
    let res = tokio::task::spawn_blocking(move || {
        // blocks arrive out of order: 5.., then 0..5, then 10..
        assert_eq!(w2.write_at(b"world", 5).unwrap(), 5);
        assert_eq!(w2.write_at(b"hello", 0).unwrap(), 5);
        assert_eq!(w2.write_at(b"!", 10).unwrap(), 1);
        w2.close()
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
    let w: Arc<dyn WriterAt> = h.file_write(&format!("/{b}/gap.bin")).await.unwrap();
    let w2 = w.clone();
    let (far, closed) = tokio::task::spawn_blocking(move || {
        let far = w2.write_at(b"x", 200 * 1024 * 1024).err().map(|e| e.to_string());
        w2.write_at(b"later", 100).unwrap(); // buffered, the bytes before it never arrive
        (far, w2.close())
    })
    .await
    .unwrap();
    assert!(far.expect("refused").contains("too far ahead"));
    assert_eq!(closed.unwrap_err().to_string(), "some file segments were not flushed from the queue");
}

#[tokio::test]
async fn write_needs_a_bucket_and_an_existing_bucket() {
    let h = alice();
    assert_eq!(h.file_write("/").await.err().expect("error").to_string(), "bucket name cannot be empty");
    let missing = h.file_write("/no-such-bucket-zz/k").await.err().expect("error");
    assert!(s3lite_errkit::has_io_kind(&missing, std::io::ErrorKind::NotFound), "{missing}");
}

#[tokio::test]
async fn commands_make_remove_and_refuse() {
    let h = alice();
    let f = fixture();
    let b = bucket("sc");

    h.file_cmd(&cmd(CmdKind::Mkdir, &format!("/{b}"))).await.unwrap();
    assert!(f.stub.has_bucket(&b));
    h.file_cmd(&cmd(CmdKind::Mkdir, &format!("/{b}/a/b"))).await.unwrap();
    assert!(f.stub.get(&b, "a/b/").is_some());

    f.stub.put(&b, "a/x.txt", b"x");
    h.file_cmd(&cmd(CmdKind::Remove, &format!("/{b}/a/x.txt"))).await.unwrap();
    assert!(f.stub.get(&b, "a/x.txt").is_none());

    f.stub.put(&b, "a/y.txt", b"y");
    h.file_cmd(&cmd(CmdKind::Rmdir, &format!("/{b}/a"))).await.unwrap();
    assert!(f.stub.get(&b, "a/y.txt").is_none() && f.stub.get(&b, "a/b/").is_none());

    for k in [CmdKind::Setstat, CmdKind::Rename, CmdKind::Link, CmdKind::Symlink] {
        let e = h.file_cmd(&cmd(k, &format!("/{b}/a"))).await.unwrap_err();
        assert_eq!(s3lite_errkit::find::<_, SftpError>(&e), Some(&SftpError::unsupported()), "{k:?}");
    }
    assert_eq!(h.file_cmd(&cmd(CmdKind::Rmdir, "/")).await.unwrap_err().to_string(), "deleting all buckets not allowed");
    assert_eq!(h.file_cmd(&cmd(CmdKind::Remove, "/")).await.unwrap_err().to_string(), "bucket name cannot be empty");
    assert_eq!(h.file_cmd(&cmd(CmdKind::Mkdir, "/")).await.unwrap_err().to_string(), "bucket name cannot be empty");
}

#[tokio::test]
async fn requests_are_signed_with_the_session_credentials() {
    let f = fixture();
    let b = bucket("sf");
    f.stub.put(&b, "k", b"v");
    let h = driver_for("svc-key", "svc-secret", "tok-123");
    h.file_stat(&format!("/{b}/k")).await.unwrap();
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
    alice().file_stat(&format!("/{b}/k")).await.unwrap();
    let traces = f.traces.lock();
    let t = traces.iter().rev().find(|t| t.Path == format!("/{b}/k") && t.FuncName == "Stat").expect("trace entry");
    assert_eq!(t.NodeName, "node-1");
    assert_eq!(t.Custom.get("user").map(String::as_str), Some(USER));
    assert_eq!(t.Custom.get("cmd").map(String::as_str), Some("Stat"));
    assert!(t.Error.is_empty());
}
