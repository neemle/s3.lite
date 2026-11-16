//! The FTP driver (`ftp::Driver`) answering FTP commands with S3 calls against the stub endpoint, signed with the
//! credentials of the logged-in user.
use crate::fixture::*;
use s3lite_gateway_ftp::cmd::NewFTPDriver;
use s3lite_gostd::vendor::ftp::{Addr, Context, Driver, FileInfo, Session};
use s3lite_gostd::vendor::io;
use s3lite_types::cmd::NotImplemented;
use std::sync::Arc;

const CLIENT_HOST: &str = "203.0.113.9";

fn ctx_for(user: &str, cmd: &str) -> Context {
    Context {
        Sess: Arc::new(Session { id: "sess-1".into(), remoteAddr: Addr(format!("{CLIENT_HOST}:40001")), loginUser: user.into(), isLogin: true }),
        Cmd: cmd.into(),
        Param: String::new(),
        Data: Default::default(),
    }
}

fn driver() -> Box<dyn Driver> {
    fixture();
    NewFTPDriver()
}

async fn read_all(rc: Box<dyn io::ReadCloser>) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let n = rc.Read(&mut buf).expect("read");
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
    }
    rc.Close().expect("close");
    out
}

#[tokio::test]
async fn check_passwd_accepts_only_the_secret_of_a_known_user() {
    let d = driver();
    let c = ctx_for("", "PASS");
    assert!(d.CheckPasswd(&c, USER, SECRET).await.unwrap());
    assert!(!d.CheckPasswd(&c, USER, "wrong").await.unwrap());
    assert!(!d.CheckPasswd(&c, USER, "").await.unwrap());
    assert!(!d.CheckPasswd(&c, "nobody", SECRET).await.unwrap(), "unknown users are refused, not errors");
    assert!(!d.CheckPasswd(&c, USER, &format!("{SECRET}x")).await.unwrap(), "a longer password with the right prefix is wrong");
}

#[tokio::test]
async fn stat_of_the_root_is_a_directory_without_any_s3_call() {
    let d = driver();
    // a temporary-credentials user cannot get an S3 client (see `unknown_and_temporary_users_get_no_s3_client`), so the
    // answer for "/" proves that no client is created for it
    let fi = d.Stat(&ctx_for(TEMP_USER, "STAT"), "/").await.unwrap();
    assert!(fi.IsDir());
    assert_eq!(fi.Name(), "/");
}

#[tokio::test]
async fn stat_of_buckets_and_objects() {
    let d = driver();
    let f = fixture();
    let b = bucket("stat");
    f.stub.put(&b, "docs/a.txt", b"12345");
    let c = ctx_for(USER, "STAT");

    let fi = d.Stat(&c, &format!("/{b}")).await.unwrap();
    assert!(fi.IsDir());
    assert_eq!(fi.Name(), b);

    let missing = d.Stat(&c, &format!("/{b}-missing")).await.err().expect("a missing bucket is an error");
    assert!(s3lite_errkit::has_io_kind(&missing, std::io::ErrorKind::NotFound), "{missing}");

    let obj = d.Stat(&c, &format!("/{b}/docs/a.txt")).await.unwrap();
    assert!(!obj.IsDir());
    assert_eq!(obj.Size(), 5);
    assert_eq!(obj.Name(), "docs/a.txt");
    assert_eq!(obj.ModTime().0.timestamp(), 1704164645, "Last-Modified of the stub: 2024-01-02T03:04:05Z");

    // a key that does not exist answers like a directory (what LIST does after STAT)
    let ghost = d.Stat(&c, &format!("/{b}/docs/sub")).await.unwrap();
    assert!(ghost.IsDir());
}

#[tokio::test]
async fn list_dir_lists_buckets_then_keys_and_prefixes() {
    let d = driver();
    let f = fixture();
    let b = bucket("list");
    f.stub.put(&b, "top.txt", b"t");
    f.stub.put(&b, "dir/inner.txt", b"i");
    let c = ctx_for(USER, "LIST");

    let mut names = Vec::new();
    d.ListDir(&c, "/", &mut |fi| { names.push((fi.Name(), fi.IsDir())); Ok(()) }).await.unwrap();
    assert!(names.contains(&(b.clone(), true)), "{names:?}");

    let mut entries = Vec::new();
    d.ListDir(&c, &format!("/{b}"), &mut |fi| { entries.push((fi.Name(), fi.IsDir(), fi.Size())); Ok(()) }).await.unwrap();
    entries.sort();
    assert_eq!(entries, [("dir".to_string(), true, 0), ("top.txt".to_string(), false, 1)]);

    let mut inner = Vec::new();
    d.ListDir(&c, &format!("/{b}/dir"), &mut |fi| { inner.push(fi.Name()); Ok(()) }).await.unwrap();
    assert_eq!(inner, ["inner.txt"]);
}

#[tokio::test]
async fn list_dir_stops_when_the_callback_fails() {
    let d = driver();
    let f = fixture();
    let b = bucket("stop");
    f.stub.put(&b, "a", b"1");
    f.stub.put(&b, "b", b"2");
    let mut seen = 0;
    let err = d.ListDir(&ctx_for(USER, "LIST"), &format!("/{b}"), &mut |_| { seen += 1; Err(anyhow::anyhow!("client went away")) }).await.unwrap_err();
    assert_eq!(err.to_string(), "client went away");
    assert_eq!(seen, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_file_streams_the_object_from_the_requested_offset() {
    let d = driver();
    let f = fixture();
    let b = bucket("get");
    f.stub.put(&b, "hello.txt", b"hello gateway");
    let c = ctx_for(USER, "RETR");

    let (n, rc) = d.GetFile(&c, &format!("/{b}/hello.txt"), 0).await.unwrap();
    assert_eq!(n, 13);
    assert_eq!(read_all(rc).await, b"hello gateway");

    let (n, rc) = d.GetFile(&c, &format!("/{b}/hello.txt"), 6).await.unwrap();
    assert_eq!(n, 7, "the size is the remaining length");
    assert_eq!(read_all(rc).await, b"gateway");

    assert!(d.GetFile(&c, &format!("/{b}/absent"), 0).await.is_err());
    assert_eq!(d.GetFile(&c, "/", 0).await.err().unwrap().to_string(), "bucket name cannot be empty");
}

#[tokio::test]
async fn put_file_stores_the_stream_and_refuses_append() {
    let d = driver();
    let f = fixture();
    let b = bucket("put");
    f.stub.put(&b, ".keep", b"");
    let c = ctx_for(USER, "STOR");

    let body = b"uploaded through ftp".to_vec();
    let n = d.PutFile(&c, &format!("/{b}/up.txt"), Box::new(std::io::Cursor::new(body.clone())), -1).await.unwrap();
    assert_eq!(n, body.len() as i64);
    assert_eq!(f.stub.get(&b, "up.txt").as_deref(), Some(&body[..]));

    let append = d.PutFile(&c, &format!("/{b}/up.txt"), Box::new(std::io::Cursor::new(vec![1u8])), 5).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, NotImplemented>(&append).is_some(), "an append is NotImplemented, got {append}");
    assert_eq!(f.stub.get(&b, "up.txt").as_deref(), Some(&body[..]), "an append is refused before anything is sent");

    let nobucket = d.PutFile(&c, "/", Box::new(std::io::Cursor::new(vec![])), -1).await.expect_err("no bucket");
    assert_eq!(nobucket.to_string(), "bucket name cannot be empty");
}

#[tokio::test]
async fn delete_make_and_rename() {
    let d = driver();
    let f = fixture();
    let b = bucket("dirs");
    let c = ctx_for(USER, "MKD");

    d.MakeDir(&c, &format!("/{b}")).await.unwrap();
    assert!(f.stub.has_bucket(&b));
    d.MakeDir(&c, &format!("/{b}/photos/2024")).await.unwrap();
    assert!(f.stub.get(&b, "photos/2024/").is_some(), "a directory is an empty key ending with a slash");

    f.stub.put(&b, "photos/2024/a.jpg", b"jpg");
    d.DeleteFile(&c, &format!("/{b}/photos/2024/a.jpg")).await.unwrap();
    assert!(f.stub.get(&b, "photos/2024/a.jpg").is_none());

    f.stub.put(&b, "photos/x.jpg", b"1");
    f.stub.put(&b, "photos/y.jpg", b"2");
    d.DeleteDir(&c, &format!("/{b}/photos")).await.unwrap();
    assert!(f.stub.get(&b, "photos/x.jpg").is_none() && f.stub.get(&b, "photos/y.jpg").is_none());

    let rename = d.Rename(&c, &format!("/{b}/a"), &format!("/{b}/b")).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, NotImplemented>(&rename).is_some(), "rename is NotImplemented, got {rename}");
    // Go parity, pinned: the error carries no text, so an FTP client sees an empty reason
    assert_eq!(rename.to_string(), "");

    assert_eq!(d.DeleteDir(&c, "/").await.unwrap_err().to_string(), "deleting all buckets not allowed");
    assert_eq!(d.DeleteFile(&c, "/").await.unwrap_err().to_string(), "bucket name cannot be empty");
    assert_eq!(d.MakeDir(&c, "/").await.unwrap_err().to_string(), "bucket name cannot be empty");
}

#[tokio::test]
async fn s3_calls_are_signed_for_the_login_user() {
    let d = driver();
    let f = fixture();
    let b = bucket("who");
    f.stub.put(&b, "k", b"v");
    d.Stat(&ctx_for(USER, "STAT"), &format!("/{b}/k")).await.unwrap();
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

    let nobody = d.Stat(&ctx_for("nobody", "STAT"), &format!("/{b}/k")).await.err().expect("unknown user");
    assert!(nobody.to_string().to_lowercase().contains("user"), "{nobody}");
    let temp = d.Stat(&ctx_for(TEMP_USER, "STAT"), &format!("/{b}/k")).await.err().expect("temporary user");
    assert_eq!(temp.to_string(), "Authentication failed, check your access credentials");
    assert!(f.stub.requests_for(&b).is_empty(), "no S3 request was made for either");
}

#[tokio::test]
async fn every_command_is_traced_with_user_command_and_node() {
    let d = driver();
    let f = fixture();
    let b = bucket("trace");
    f.stub.put(&b, "k", b"v");
    let mut c = ctx_for(USER, "SIZE");
    c.Param = format!("/{b}/k");
    d.Stat(&c, &format!("/{b}/k")).await.unwrap();
    let traces = f.traces.lock();
    let t = traces.iter().rev().find(|t| t.Path == format!("/{b}/k")).expect("a trace entry for the path");
    assert_eq!(t.FuncName, "SIZE");
    assert_eq!(t.NodeName, "node-1");
    assert_eq!(t.Custom.get("user").map(String::as_str), Some(USER));
    assert_eq!(t.Custom.get("param").map(String::as_str), Some(&*format!("/{b}/k")));
    assert_eq!(t.Custom.get("login").map(String::as_str), Some("true"));
}
