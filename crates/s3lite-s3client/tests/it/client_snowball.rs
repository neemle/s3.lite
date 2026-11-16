//! Snowball (tar archive upload) and fan-out PUT.
use s3lite_time::Timestamp;
use crate::common::*;
use crate::fake::{Fake, Resp};
use crate::memstore::MemS3;
use base64::Engine as _;
use bytes::Bytes;
use s3lite_s3client::{credentials, PutObjectFanOutEntry, Options, SnowballObject, SnowballOptions, ToErrorResponse};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Arc;
use tokio::sync::mpsc;

/// One entry of a tar stream: (typeflag, name, payload).
fn tar_entries(tar: &[u8]) -> Vec<(u8, String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 512 <= tar.len() {
        let h = &tar[i..i + 512];
        if h.iter().all(|b| *b == 0) {
            break;
        }
        let name = String::from_utf8_lossy(&h[..100]).trim_end_matches('\0').to_string();
        let size = usize::from_str_radix(String::from_utf8_lossy(&h[124..135]).trim_matches('\0').trim(), 8).unwrap();
        let flag = h[156];
        out.push((flag, name, tar[i + 512..i + 512 + size].to_vec()));
        i += 512 + size.div_ceil(512) * 512;
    }
    out
}

fn obj(key: &str, content: Box<dyn std::any::Any + Send>, size: i64) -> SnowballObject {
    SnowballObject { Key: key.into(), Size: size, Content: content, ModTime: Timestamp(chrono::DateTime::parse_from_rfc3339("2024-01-02T03:04:05Z").unwrap().with_timezone(&chrono::Utc)), ..Default::default() }
}

async fn feed(objs: Vec<SnowballObject>) -> mpsc::Receiver<SnowballObject> {
    let (tx, rx) = mpsc::channel(objs.len().max(1));
    for o in objs {
        tx.send(o).await.unwrap();
    }
    rx
}

fn archive_of(s3: &MemS3) -> Vec<(u8, String, Vec<u8>)> {
    let name = s3.state.lock().unwrap().objects.keys().find(|k| k.contains("snowball-")).cloned().expect("archive object");
    tar_entries(&s3.get(&name).unwrap())
}

#[tokio::test]
async fn objects_are_packed_into_one_tar_archive() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let closed = Arc::new(AtomicI32::new(0));
    let mut with_meta = obj("meta.txt", Box::new(b"meta".to_vec()), 4);
    with_meta.VersionID = "v1".into();
    with_meta.Headers.Set("Content-Type", "text/plain");
    let cl = closed.clone();
    with_meta.Close = Some(Box::new(move || {
        cl.fetch_add(1, Ordering::SeqCst);
    }));
    let long_name = format!("{}/leaf.txt", "d".repeat(120));
    let objs = vec![
        obj("vec.txt", Box::new(b"from vec".to_vec()), 8),
        obj("bytes.txt", Box::new(Bytes::from_static(b"from bytes")), 10),
        obj("string.txt", Box::new(String::from("from string")), 11),
        obj("cursor.txt", Box::new(std::io::Cursor::new(b"from cursor".to_vec())), 11),
        with_meta,
        obj(&long_name, Box::new(b"long".to_vec()), 4),
        obj("zero.txt", Box::new(Vec::<u8>::new()), 0),
    ];
    let rx = feed(objs).await;
    let opts = SnowballOptions { Opts: s3lite_s3client::PutObjectOptions { ContentType: "application/x-tar".into(), ..Default::default() }, ..Default::default() };
    c.PutObjectsSnowball(&(), "bucket", opts, rx).await.unwrap();
    let put = s3.fake.requests().into_iter().find(|r| r.method == "PUT" && r.path.contains("snowball-")).unwrap();
    assert_eq!(put.header("x-amz-meta-snowball-auto-extract"), Some("true"));
    assert!(put.path.ends_with(".tar"));
    let entries = archive_of(&s3);
    let plain: Vec<(&str, &[u8])> = entries.iter().filter(|(f, _, _)| *f == b'0').map(|(_, n, d)| (n.as_str(), d.as_slice())).collect();
    assert_eq!(plain[0], ("vec.txt", &b"from vec"[..]));
    assert_eq!(plain[1], ("bytes.txt", &b"from bytes"[..]));
    assert_eq!(plain[2], ("string.txt", &b"from string"[..]));
    assert_eq!(plain[3], ("cursor.txt", &b"from cursor"[..]));
    assert_eq!(plain[4], ("meta.txt", &b"meta"[..]));
    assert_eq!(plain[6].0, "zero.txt");
    assert_eq!(closed.load(Ordering::SeqCst), 1);
    // PAX headers carry the version, the metadata and long names
    let pax: Vec<String> = entries.iter().filter(|(f, _, _)| *f == b'x').map(|(_, _, d)| String::from_utf8_lossy(d).to_string()).collect();
    assert_eq!(pax.len(), 2);
    assert!(pax[0].contains("minio.versionId=v1") && pax[0].contains("minio.metadata.Content-Type=text/plain"), "{}", pax[0]);
    assert!(pax[1].contains(&format!("path={}", long_name)), "{}", pax[1]);
    // the archive ends with two empty blocks
    let name = s3.state.lock().unwrap().objects.keys().find(|k| k.contains("snowball-")).cloned().unwrap();
    let tar = s3.get(&name).unwrap();
    assert_eq!(tar.len() % 512, 0);
    assert!(tar[tar.len() - 1024..].iter().all(|b| *b == 0));
}

#[tokio::test]
async fn an_empty_stream_uploads_nothing() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let (tx, rx) = mpsc::channel(1);
    drop(tx);
    c.PutObjectsSnowball(&(), "bucket", SnowballOptions::default(), rx).await.unwrap();
    assert_eq!(s3.fake.count(), 0);
    assert_eq!(ToErrorResponse(&c.PutObjectsSnowball(&(), "x", SnowballOptions::default(), mpsc::channel(1).1).await.unwrap_err()).Code, "InvalidBucketName");
}

#[tokio::test]
async fn content_errors_abort_unless_skipped() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    // content shorter than the announced size
    let rx = feed(vec![obj("short", Box::new(b"abc".to_vec()), 10)]).await;
    let e = tokio::time::timeout(std::time::Duration::from_secs(5), c.PutObjectsSnowball(&(), "bucket", SnowballOptions::default(), rx)).await.unwrap().unwrap_err();
    assert_eq!(e.to_string(), "unexpected EOF");
    // unsupported content type
    let rx = feed(vec![obj("odd", Box::new(42u8), 1)]).await;
    let e = tokio::time::timeout(std::time::Duration::from_secs(5), c.PutObjectsSnowball(&(), "bucket", SnowballOptions::default(), rx)).await.unwrap().unwrap_err();
    assert_eq!(ToErrorResponse(&e).Code, "InvalidArgument");
    // with SkipErrs the bad object is dropped and the rest uploads
    let rx = feed(vec![obj("odd", Box::new(42u8), 1), obj("good", Box::new(b"ok".to_vec()), 2)]).await;
    c.PutObjectsSnowball(&(), "bucket", SnowballOptions { SkipErrs: true, ..Default::default() }, rx).await.unwrap();
    let entries = archive_of(&s3);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].1, "good");
    // only bad objects with SkipErrs: nothing to upload, the object count stays
    let before = s3.fake.count();
    let rx = feed(vec![obj("odd", Box::new(42u8), 1)]).await;
    c.PutObjectsSnowball(&(), "bucket", SnowballOptions { SkipErrs: true, ..Default::default() }, rx).await.unwrap();
    assert_eq!(s3.fake.count(), before);
}

#[tokio::test]
async fn a_failed_object_poisons_the_following_ones_when_errors_are_skipped() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let closed = Arc::new(AtomicI32::new(0));
    let cl = closed.clone();
    let mut second = obj("second", Box::new(b"x".to_vec()), 1);
    second.Close = Some(Box::new(move || {
        cl.fetch_add(1, Ordering::SeqCst);
    }));
    let rx = feed(vec![obj("short", Box::new(b"abc".to_vec()), 10), second]).await;
    let e = c.PutObjectsSnowball(&(), "bucket", SnowballOptions { SkipErrs: true, ..Default::default() }, rx).await.unwrap_err();
    assert!(e.to_string().contains("missed writing 7 bytes"), "{}", e);
    assert_eq!(closed.load(Ordering::SeqCst), 1, "the object that is not consumed is still closed");
    assert_eq!(s3.fake.count(), 0);
    // the missed bytes are reported at the end as well
    let rx = feed(vec![obj("short", Box::new(b"abc".to_vec()), 10)]).await;
    let e = c.PutObjectsSnowball(&(), "bucket", SnowballOptions { SkipErrs: true, ..Default::default() }, rx).await.unwrap_err();
    assert!(e.to_string().contains("missed writing 7 bytes"), "{}", e);
}

struct Marker(Vec<u8>);

/// Content whose reader fails after `ok` bytes.
struct FailMarker {
    ok: usize,
}

struct FailingReader {
    left: usize,
}

impl tokio::io::AsyncRead for FailingReader {
    fn poll_read(self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>, buf: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        let this = self.get_mut();
        if this.left == 0 {
            return std::task::Poll::Ready(Err(std::io::Error::other("content source failed")));
        }
        let n = buf.remaining().min(this.left);
        buf.put_slice(&vec![b'z'; n]);
        this.left -= n;
        std::task::Poll::Ready(Ok(()))
    }
}

fn resolve_marker(c: &(dyn std::any::Any + Send)) -> Option<Box<dyn tokio::io::AsyncRead + Send + Unpin>> {
    if let Some(f) = c.downcast_ref::<FailMarker>() {
        return Some(Box::new(FailingReader { left: f.ok }));
    }
    c.downcast_ref::<Marker>().map(|m| Box::new(std::io::Cursor::new(m.0.clone())) as Box<dyn tokio::io::AsyncRead + Send + Unpin>)
}

#[tokio::test]
async fn custom_content_types_are_resolved_through_the_resolver_of_the_call() {
    let hooked = SnowballOptions { Resolver: Some(resolve_marker), ..Default::default() };
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let rx = feed(vec![obj("custom", Box::new(Marker(b"hook".to_vec())), 4), obj("other", Box::new(7u8), 1)]).await;
    let e = c.PutObjectsSnowball(&(), "bucket", hooked.clone(), rx).await.unwrap_err();
    assert_eq!(ToErrorResponse(&e).Code, "InvalidArgument", "types the hook does not know stay unsupported");
    let rx = feed(vec![obj("custom", Box::new(Marker(b"hook".to_vec())), 4)]).await;
    c.PutObjectsSnowball(&(), "bucket", hooked.clone(), rx).await.unwrap();
    assert_eq!(archive_of(&s3)[0].2, b"hook");
}

#[tokio::test]
async fn a_failing_content_reader_aborts_or_poisons_the_archive() {
    let hooked = SnowballOptions { Resolver: Some(resolve_marker), ..Default::default() };
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let rx = feed(vec![obj("bad", Box::new(FailMarker { ok: 2 }), 10)]).await;
    let e = c.PutObjectsSnowball(&(), "bucket", hooked.clone(), rx).await.unwrap_err();
    assert_eq!(e.to_string(), "content source failed");
    // skipping the error leaves the tar stream short by the unread bytes: the next object is refused
    let rx = feed(vec![obj("bad", Box::new(FailMarker { ok: 2 }), 10), obj("next", Box::new(b"x".to_vec()), 1)]).await;
    let e = c.PutObjectsSnowball(&(), "bucket", SnowballOptions { SkipErrs: true, ..hooked.clone() }, rx).await.unwrap_err();
    assert!(e.to_string().contains("missed writing 8 bytes"), "{}", e);
    assert_eq!(s3.fake.count(), 0);
}

#[tokio::test]
async fn objects_without_a_mod_time_get_the_current_time() {
    let s3 = MemS3::start().await;
    let c = client(&s3.fake);
    let mut o = obj("now.txt", Box::new(b"n".to_vec()), 1);
    o.ModTime = Timestamp::default();
    let rx = feed(vec![o]).await;
    c.PutObjectsSnowball(&(), "bucket", SnowballOptions::default(), rx).await.unwrap();
    let name = s3.state.lock().unwrap().objects.keys().find(|k| k.contains("snowball-")).cloned().unwrap();
    let tar = s3.get(&name).unwrap();
    let mtime = u64::from_str_radix(String::from_utf8_lossy(&tar[136..147]).trim_matches('\0').trim(), 8).unwrap();
    assert!(mtime > 1_600_000_000, "{}", mtime);
}

fn fanout_reply(entries: &str) -> Resp {
    Resp::ok().body(entries.as_bytes())
}

#[tokio::test]
async fn fan_out_posts_a_signed_policy_form() {
    let fake = Fake::start(|_| fanout_reply("{\"key\":\"a\",\"etag\":\"e1\",\"versionId\":\"v1\"}\n{\"key\":\"b\",\"error\":\"nope\"}\n")).await;
    let c = client_with(&fake, |o| o.Creds = credentials::NewStaticV4(AK, SK, "session"));
    let entries = vec![
        PutObjectFanOutEntry { Key: "a".into(), ContentType: "text/plain".into(), ..Default::default() },
        PutObjectFanOutEntry { Key: "b".into(), UserMetadata: [("k".to_string(), "v".to_string())].into(), ..Default::default() },
    ];
    let out = c.PutObjectFanOut(&(), "bucket", rd(b"shared".to_vec()), entries).await.unwrap();
    assert_eq!(out.len(), 2);
    assert_eq!((out[0].Key.as_str(), out[0].ETag.as_str(), out[0].VersionID.as_str()), ("a", "e1", "v1"));
    assert_eq!(out[1].Error, "nope");
    let r = fake.last();
    assert_eq!((r.method.as_str(), r.path.as_str()), ("POST", "/bucket/"));
    let ct = r.header("content-type").unwrap();
    assert!(ct.starts_with("multipart/form-data; boundary="));
    let body = r.body_str();
    for field in ["bucket", "key", "x-amz-date", "x-amz-algorithm", "x-amz-credential", "x-amz-security-token", "policy", "x-amz-signature", "x-minio-fanout-list"] {
        assert!(body.contains(&format!("name=\"{}\"", field)), "{}", field);
    }
    assert!(body.contains("name=\"file\"; filename=\"fanout-content\""));
    assert!(body.contains("shared"));
    assert!(body.contains("{\"key\":\"a\",\"contentType\":\"text/plain\"}"), "{}", body);
    // the policy document is bound to the bucket and carries the session token condition
    let policy_b64 = body.split("name=\"policy\"\r\n\r\n").nth(1).unwrap().split("\r\n").next().unwrap();
    let policy = String::from_utf8(base64::engine::general_purpose::STANDARD.decode(policy_b64).unwrap()).unwrap();
    assert!(policy.contains("\"$bucket\"") && policy.contains("bucket") && policy.contains("$x-amz-security-token"), "{}", policy);
    // the signature is the HMAC of the policy with the derived signing key
    let sig = body.split("name=\"x-amz-signature\"\r\n\r\n").nth(1).unwrap().split("\r\n").next().unwrap();
    assert_eq!(sig.len(), 64);
}

#[tokio::test]
async fn fan_out_validates_input_and_reports_failures() {
    let fake = Fake::start(|_| Resp::error(403, "AccessDenied", "denied")).await;
    let c = client(&fake);
    let one = || vec![PutObjectFanOutEntry { Key: "a".into(), ..Default::default() }];
    let data = || rd(b"x".to_vec());
    assert!(ToErrorResponse(&c.PutObjectFanOut(&(), "x", data(), one()).await.unwrap_err()).Code == "InvalidBucketName");
    assert!(c.PutObjectFanOut(&(), "bucket", data(), vec![]).await.unwrap_err().to_string().contains("should not be empty"));
    let e = c.PutObjectFanOut(&(), "bucket", data(), vec![PutObjectFanOutEntry::default()]).await.unwrap_err();
    assert!(ToErrorResponse(&e).Message.contains("key cannot be empty"));
    let e = c.PutObjectFanOut(&(), "bucket", data(), one()).await.unwrap_err();
    assert_eq!(ToErrorResponse(&e).Code, "AccessDenied");
    let anon = client_with(&fake, |o| o.Creds = credentials::NewStaticV4("", "", ""));
    let e = anon.PutObjectFanOut(&(), "bucket", data(), one()).await.unwrap_err();
    assert!(ToErrorResponse(&e).Message.contains("anonymous"));
    // a response that is not a stream of json documents
    let junk = constant(Resp::ok().body(b"not json")).await;
    assert!(client(&junk).PutObjectFanOut(&(), "bucket", data(), one()).await.is_err());
    // no session token: the field and the policy condition are omitted
    let ok = constant(Resp::ok().body(b"")).await;
    let out = client(&ok).PutObjectFanOut(&(), "bucket", data(), one()).await.unwrap();
    assert!(out.is_empty());
    assert!(!ok.last().body_str().contains("x-amz-security-token"));
    let _ = Options::<()>::default();
}
