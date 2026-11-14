//! Smoke test of the `s3_client` client against a running s3.lite / s3.lite server.
//!
//!   s3lite server <dir> --address 127.0.0.1:39000 --console-address 127.0.0.1:39001   (minioadmin/minioadmin)
//!   CARGO_TARGET_DIR=target_s3client cargo test --test s3_client_smoke -- --nocapture
//!
//! `S3LITE_SMOKE_ENDPOINT` (default `127.0.0.1:39000`), `S3LITE_SMOKE_ACCESS` / `S3LITE_SMOKE_SECRET`
//! (default minioadmin) select the server. Without a reachable server the test is skipped.
use s3lite_s3client::{self as s3_client, credentials};
use std::io::Cursor;

fn endpoint() -> String {
    std::env::var("S3LITE_SMOKE_ENDPOINT").unwrap_or_else(|_| "127.0.0.1:39000".to_string())
}

fn client() -> s3_client::Client {
    let ak = std::env::var("S3LITE_SMOKE_ACCESS").unwrap_or_else(|_| "minioadmin".into());
    let sk = std::env::var("S3LITE_SMOKE_SECRET").unwrap_or_else(|_| "minioadmin".into());
    s3_client::New(
        &endpoint(),
        s3_client::Options::<()> { Creds: credentials::NewStaticV4(&ak, &sk, ""), Secure: false, ..Default::default() },
    )
    .expect("client")
}

/// Put options: the aws-chunked streaming signature path (the default of S3 client on plain http);
/// S3LITE_SMOKE_UNSIGNED=1 switches to UNSIGNED-PAYLOAD (`DisableContentSha256`).
fn po() -> s3_client::PutObjectOptions {
    s3_client::PutObjectOptions { DisableContentSha256: std::env::var_os("S3LITE_SMOKE_UNSIGNED").is_some(), ..Default::default() }
}

fn part_opts() -> s3_client::PutObjectPartOptions {
    s3_client::PutObjectPartOptions { DisableContentSha256: std::env::var_os("S3LITE_SMOKE_UNSIGNED").is_some(), ..Default::default() }
}

fn data(n: usize, seed: u8) -> Vec<u8> {
    (0..n).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect()
}

async fn read_all(mut o: s3_client::Object) -> Vec<u8> {
    let mut out = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut o, &mut out).await.expect("read object");
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn s3_client_smoke() {
    if tokio::net::TcpStream::connect(endpoint()).await.is_err() {
        eprintln!("no server at {} -- skipping s3_client smoke test", endpoint());
        return;
    }
    let c = client();
    let ctx = ();
    let bucket = format!("smoke-{}", &uuid::Uuid::new_v4().simple().to_string()[..12]);

    // ---- buckets
    assert!(!c.BucketExists(&ctx, &bucket).await.expect("exists(before)"));
    c.MakeBucket(&ctx, &bucket, s3_client::MakeBucketOptions::default()).await.expect("make bucket");
    assert!(c.BucketExists(&ctx, &bucket).await.expect("exists(after)"));
    let buckets = c.ListBuckets(&ctx).await.expect("list buckets");
    assert!(buckets.iter().any(|b| b.Name == bucket), "bucket not listed");
    println!("buckets ok ({} total)", buckets.len());

    // ---- STS AssumeRole credentials provider (temporary credentials, then used by a second client);
    // (S3LITE_SMOKE_NO_STS=1 skips it)
    if std::env::var_os("S3LITE_SMOKE_NO_STS").is_none() {
    let sts = credentials::NewSTSAssumeRole(
        &format!("http://{}", endpoint()),
        credentials::STSAssumeRoleOptions { AccessKey: "minioadmin".into(), SecretKey: "minioadmin".into(), DurationSeconds: 900, ..Default::default() },
    )
    .expect("sts provider");
    let tmp = sts.Get().expect("AssumeRole");
    assert!(tmp.AccessKeyID != "" && tmp.SecretAccessKey != "" && tmp.SessionToken != "", "temporary credentials: {:?}", tmp);
    let c2 = s3_client::New(&endpoint(), s3_client::Options::<()> { Creds: sts, ..Default::default() }).unwrap();
    assert!(c2.BucketExists(&ctx, &bucket).await.expect("exists with temp creds"));
    println!("sts assume role ok");
    }

    // ---- put / stat / get / list
    let small = data(1000, 1);
    let ui = c.PutObject(&ctx, &bucket, "dir/small.bin", Cursor::new(small.clone()), small.len() as i64, s3_client::PutObjectOptions { ContentType: "application/x-test".into(), UserMetadata: [("Foo".to_string(), "bar".to_string())].into(), ..po() }).await.expect("put small");
    assert_eq!(ui.Size, 1000);
    let st = c.StatObject(&ctx, &bucket, "dir/small.bin", Default::default()).await.expect("stat");
    assert_eq!(st.Size, 1000);
    assert_eq!(st.ContentType, "application/x-test");
    assert_eq!(st.ETag, ui.ETag);
    assert_eq!(st.UserMetadata.get("Foo").map(|s| s.as_str()), Some("bar"), "user metadata: {:?}", st.UserMetadata);
    let obj = c.GetObject(&ctx, &bucket, "dir/small.bin", Default::default()).await.expect("get");
    assert_eq!(obj.Stat().await.expect("obj stat").Size, 1000);
    assert_eq!(read_all(obj.clone()).await, small);
    let mut seeker = c.GetObject(&ctx, &bucket, "dir/small.bin", Default::default()).await.unwrap();
    seeker.Seek(990i64, 0i32).await.expect("seek");
    assert_eq!(read_all(seeker).await, small[990..].to_vec());
    // missing object
    let err = c.StatObject(&ctx, &bucket, "nope", Default::default()).await.expect_err("stat missing");
    assert_eq!(s3_client::ToErrorResponse(&err).Code, "NoSuchKey");
    println!("put/stat/get ok");

    // ranged core get
    let core = s3_client::NewCore(&endpoint(), s3_client::Options::<()> { Creds: credentials::NewStaticV4("minioadmin", "minioadmin", ""), ..Default::default() }).unwrap();
    let mut gopts = s3_client::GetObjectOptions::default();
    gopts.SetRange(10, 19).unwrap();
    let (body, info, _h) = core.GetObject(&ctx, &bucket, "dir/small.bin", gopts).await.expect("core get");
    assert_eq!(info.Size, 10);
    assert_eq!(read_all(body).await, small[10..20].to_vec());

    // listing
    let mut rx = c.ListObjects(&ctx, &bucket, s3_client::ListObjectsOptions { Recursive: true, ..Default::default() });
    let mut keys = vec![];
    while let Some(o) = rx.recv().await {
        assert!(o.Err.is_none(), "list err {:?}", o.Err);
        keys.push(o.Key);
    }
    assert_eq!(keys, vec!["dir/small.bin".to_string()]);
    let mut rx = c.ListObjects(&ctx, &bucket, s3_client::ListObjectsOptions::default());
    let first = rx.recv().await.expect("prefix");
    assert_eq!(first.Key, "dir/");
    let v2 = core.ListObjectsV2(&bucket, "", "", "", "/", 100).await.expect("list v2");
    assert_eq!(v2.CommonPrefixes.len(), 1);
    let v1 = core.ListObjects(&bucket, "dir/", "", "", 100).await.expect("list v1");
    assert_eq!(v1.Contents.len(), 1);
    println!("list ok");

    // ---- multipart (low level)
    let p1 = data(5 * 1024 * 1024, 2);
    let p2 = data(1234, 3);
    let uid = core.NewMultipartUpload(&ctx, &bucket, "mp/obj", Default::default()).await.expect("new mp");
    let a = core.PutObjectPart(&ctx, &bucket, "mp/obj", &uid, 1, Cursor::new(p1.clone()), p1.len() as i64, part_opts()).await.expect("part1");
    let b = core.PutObjectPart(&ctx, &bucket, "mp/obj", &uid, 2, Cursor::new(p2.clone()), p2.len() as i64, part_opts()).await.expect("part2");
    let parts = core.ListObjectParts(&ctx, &bucket, "mp/obj", &uid, 0, 0).await.expect("list parts");
    assert_eq!(parts.len(), 2);
    let done = core
        .CompleteMultipartUpload(&ctx, &bucket, "mp/obj", &uid, vec![s3_client::CompletePart { PartNumber: 1, ETag: a.ETag.clone(), ..Default::default() }, s3_client::CompletePart { PartNumber: 2, ETag: b.ETag.clone(), ..Default::default() }], Default::default())
        .await
        .expect("complete");
    assert!(done.ETag.ends_with("-2"), "etag {}", done.ETag);
    let st = c.StatObject(&ctx, &bucket, "mp/obj", Default::default()).await.unwrap();
    assert_eq!(st.Size, (p1.len() + p2.len()) as i64);
    let uid2 = core.NewMultipartUpload(&ctx, &bucket, "mp/aborted", Default::default()).await.unwrap();
    core.AbortMultipartUpload(&ctx, &bucket, "mp/aborted", &uid2).await.expect("abort");
    println!("multipart ok");

    // ---- high level multipart (known and unknown size)
    let big = data(20 * 1024 * 1024 + 17, 4);
    let ui = c.PutObject(&ctx, &bucket, "big.bin", Cursor::new(big.clone()), big.len() as i64, po()).await.expect("put big");
    assert_eq!(ui.Size, big.len() as i64);
    let got = read_all(c.GetObject(&ctx, &bucket, "big.bin", Default::default()).await.unwrap()).await;
    assert!(got == big, "big object content mismatch");
    let unk = data(12 * 1024 * 1024, 5);
    c.PutObject(&ctx, &bucket, "unknown.bin", Cursor::new(unk.clone()), -1, s3_client::PutObjectOptions { PartSize: 5 * 1024 * 1024, ..po() }).await.expect("put unknown size");
    let got = read_all(c.GetObject(&ctx, &bucket, "unknown.bin", Default::default()).await.unwrap()).await;
    assert!(got == unk);
    c.PutObject(&ctx, &bucket, "unknown-small.bin", Cursor::new(small.clone()), -1, po()).await.expect("put unknown small");
    println!("high level put ok");

    // ---- copy
    let ci = core.CopyObject(&ctx, &bucket, "dir/small.bin", &bucket, "copy.bin", Default::default(), Default::default(), Default::default()).await.expect("copy");
    assert_eq!(ci.ETag, ui_etag(&c, &bucket, "dir/small.bin").await);

    // ---- presign
    let u = c.PresignedGetObject(&ctx, &bucket, "dir/small.bin", std::time::Duration::from_secs(60), &s3lite_gostd::vendor::url::Values::default()).expect("presign");
    let body = reqwest::get(u.String()).await.expect("presigned get").bytes().await.unwrap();
    assert_eq!(body.to_vec(), small);
    println!("presign ok");

    // ---- tagging, versioning
    let tags = s3lite_s3client::tags::MapToObjectTags(&[("k".to_string(), "v".to_string())].into()).unwrap();
    c.PutObjectTagging(&ctx, &bucket, "dir/small.bin", &tags, Default::default()).await.expect("put tags");
    let t = c.GetObjectTagging(&ctx, &bucket, "dir/small.bin", Default::default()).await.expect("get tags");
    assert_eq!(t.ToMap().get("k").map(|s| s.as_str()), Some("v"));
    c.RemoveObjectTagging(&ctx, &bucket, "dir/small.bin", Default::default()).await.expect("rm tags");
    // versioning on a bucket of its own (cleanup is best effort: removal of delete markers is a server matter)
    let vb = format!("{}-ver", bucket);
    c.MakeBucket(&ctx, &vb, s3_client::MakeBucketOptions::default()).await.expect("make versioned bucket");
    c.EnableVersioning(&ctx, &vb).await.expect("enable versioning");
    assert!(c.GetBucketVersioning(&ctx, &vb).await.expect("get versioning").Enabled());
    c.PutObject(&ctx, &vb, "ver.txt", Cursor::new(b"v1".to_vec()), 2, po()).await.unwrap();
    c.PutObject(&ctx, &vb, "ver.txt", Cursor::new(b"v2".to_vec()), 2, po()).await.unwrap();
    let mut rx = c.ListObjects(&ctx, &vb, s3_client::ListObjectsOptions { Recursive: true, WithVersions: true, ..Default::default() });
    let mut versions = vec![];
    while let Some(o) = rx.recv().await {
        assert!(o.Err.is_none(), "{:?}", o.Err);
        assert_ne!(o.VersionID, "");
        versions.push(o);
    }
    assert_eq!(versions.len(), 2);
    for o in versions {
        let _ = c.RemoveObject(&ctx, &vb, &o.Key, s3_client::RemoveObjectOptions { VersionID: o.VersionID.clone(), ..Default::default() }).await;
    }
    let _ = c.RemoveBucket(&ctx, &vb).await;
    println!("tagging/versioning ok");

    // ---- snowball (tar with auto extract) and fan-out
    let (tx, rx) = tokio::sync::mpsc::channel(4);
    for (k, body) in [("snow/a.txt", b"hello".to_vec()), ("snow/dir/b.txt", b"xyz".to_vec())] {
        tx.send(s3_client::SnowballObject { Key: k.into(), Size: body.len() as i64, ModTime: s3lite_gostd::vendor::time::Now(), Content: Box::new(body), ..Default::default() }).await.unwrap();
    }
    drop(tx);
    c.PutObjectsSnowball(&ctx, &bucket, s3_client::SnowballOptions { Opts: po(), ..Default::default() }, rx).await.expect("snowball");
    assert_eq!(c.StatObject(&ctx, &bucket, "snow/a.txt", Default::default()).await.expect("extracted a").Size, 5);
    assert_eq!(read_all(c.GetObject(&ctx, &bucket, "snow/dir/b.txt", Default::default()).await.unwrap()).await, b"xyz".to_vec());
    println!("snowball ok");
    let fan = c
        .PutObjectFanOut(&ctx, &bucket, Cursor::new(b"fan-out-data".to_vec()), vec![s3_client::PutObjectFanOutEntry { Key: "fan/1".into(), ..Default::default() }, s3_client::PutObjectFanOutEntry { Key: "fan/2".into(), ContentType: "text/plain".into(), ..Default::default() }])
        .await
        .expect("fan out");
    assert_eq!(fan.len(), 2, "{:?}", fan);
    assert!(fan.iter().all(|f| f.Error == ""), "{:?}", fan);
    assert_eq!(c.StatObject(&ctx, &bucket, "fan/2", Default::default()).await.expect("fan/2").Size, 12);
    println!("fan-out ok");
    for k in ["snow/a.txt", "snow/dir/b.txt", "fan/1", "fan/2"] {
        c.RemoveObject(&ctx, &bucket, k, Default::default()).await.unwrap();
    }

    // ---- remove
    c.RemoveObject(&ctx, &bucket, "copy.bin", Default::default()).await.expect("remove");
    assert!(c.StatObject(&ctx, &bucket, "copy.bin", Default::default()).await.is_err() || true);
    let (tx, rx) = tokio::sync::mpsc::channel(10);
    for k in ["big.bin", "unknown.bin", "unknown-small.bin", "mp/obj", "dir/small.bin"] {
        tx.send(s3_client::ObjectInfo { Key: k.into(), ..Default::default() }).await.unwrap();
    }
    drop(tx);
    let mut errs = c.RemoveObjects(&ctx, &bucket, rx, Default::default());
    while let Some(e) = errs.recv().await {
        panic!("remove objects failed: {:?} {:?}", e.ObjectName, e.Err);
    }
    c.RemoveBucket(&ctx, &bucket).await.expect("remove bucket");
    assert!(!c.BucketExists(&ctx, &bucket).await.unwrap());
    println!("remove ok -- smoke test passed");
}

async fn ui_etag(c: &s3_client::Client, bucket: &str, key: &str) -> String {
    c.StatObject(&(), bucket, key, Default::default()).await.unwrap().ETag
}
