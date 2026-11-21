//! A storage call that fails in the middle of an operation: every operation is run once for each call it makes to the object
//! layer, with that one call failing. Whatever call it is, the answer is a complete S3 reply (the operation went through, or
//! the error document names a code and the request), and what failed leaves nothing half done behind.
use super::{run, FaultyObjects, Gateway, Reply, Req, Setup};
use futures::future::BoxFuture;
use http::StatusCode;
use std::sync::Arc;

const VERSIONING_ON: &str = "<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>";
const TAGS: &str = "<Tagging><TagSet><Tag><Key>k</Key><Value>v</Value></Tag></TagSet></Tagging>";
const CORS: &str = "<CORSConfiguration><CORSRule><AllowedOrigin>*</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>";
const LIFECYCLE: &str = "<LifecycleConfiguration><Rule><ID>r</ID><Status>Enabled</Status><Filter><Prefix>a/</Prefix></Filter><Expiration><Days>1</Days></Expiration></Rule></LifecycleConfiguration>";
const ENCRYPTION: &str = "<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>";
const NOTIFICATION: &str = "<NotificationConfiguration></NotificationConfiguration>";
const LOCK: &str = "<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>GOVERNANCE</Mode><Days>1</Days></DefaultRetention></Rule></ObjectLockConfiguration>";
const RETENTION: &str = "<Retention><Mode>GOVERNANCE</Mode><RetainUntilDate>2037-01-01T00:00:00.000Z</RetainUntilDate></Retention>";
const HOLD: &str = "<LegalHold><Status>ON</Status></LegalHold>";

/// A server whose object layer fails where it is told to.
struct Site {
    gateway: &'static Gateway,
    faulty: Arc<FaultyObjects>,
    /// The metadata of the bucket is dropped from the memory of the server before the request, so that the request reads it from the
    /// drives (through the failing layer) as the first request after a restart does.
    cold: std::cell::Cell<bool>,
}

async fn site() -> Site {
    let gateway: &'static Gateway = Box::leak(Box::new(Gateway::start(Setup { faulty: true, ..Setup::full() }).await));
    let faulty = gateway.faulty.clone().expect("the object layer of the gateway is a faulty one");
    Site { gateway, faulty, cold: std::cell::Cell::new(false) }
}

/// What a bucket of a run starts with.
#[derive(Clone, Copy)]
enum Start {
    /// The bucket does not exist.
    Nothing,
    /// An empty bucket.
    Bucket,
    /// A versioned bucket holding `obj` (two versions) and `other`.
    Versioned,
    /// A bucket with object lock holding `obj` and `other`.
    Locked,
}

async fn prepare(gateway: &Gateway, name: &str, start: Start) {
    let ok = |reply: Reply| assert_eq!(reply.status, StatusCode::OK, "{}", reply.shown());
    match start {
        Start::Nothing => return,
        Start::Bucket | Start::Versioned => ok(Req::put(name).send(gateway).await),
        Start::Locked => ok(Req::put(name).header("x-amz-bucket-object-lock-enabled", "true").send(gateway).await),
    }
    if matches!(start, Start::Versioned) {
        ok(Req::put(name).query("versioning", "").body(VERSIONING_ON).send(gateway).await);
    }
    if matches!(start, Start::Versioned | Start::Locked) {
        ok(Req::put(&format!("{name}/obj")).body("first version").send(gateway).await);
        ok(Req::put(&format!("{name}/obj")).body("second version, longer").send(gateway).await);
        ok(Req::put(&format!("{name}/other")).body("other").send(gateway).await);
    }
}

/// Every reply of the sweep is a whole answer.
fn assert_complete(replies: &[Reply], what: &str) {
    for reply in replies {
        if reply.status.is_success() {
            continue;
        }
        assert!(!reply.error_code().is_empty(), "{what}: an error document names its code: {}", reply.shown());
        assert!(reply.element("RequestId").is_some_and(|id| !id.is_empty()), "{what}: the error names the request: {}", reply.shown());
    }
}

impl Site {
    /// Runs the request of `build` once per storage call it makes (a fresh bucket each time, in the state `start` gives it) with that
    /// call failing, and gives the replies.
    async fn sweep(&self, what: &str, start: Start, build: impl Fn(&str) -> Req) -> Vec<Reply> {
        self.sweep_with(what, start, |_, _| Box::pin(async {}), build).await
    }

    /// The same, with more to set up after the bucket is made.
    async fn sweep_with(
        &self,
        what: &str,
        start: Start,
        more: impl Fn(&'static Gateway, String) -> BoxFuture<'static, ()>,
        build: impl Fn(&str) -> Req,
    ) -> Vec<Reply> {
        let gateway: &'static Gateway = self.gateway;
        let cold = self.cold.get();
        let current = parking_lot::Mutex::new(String::new());
        let replies = self
            .faulty
            .sweep(
                || {
                    let name = gateway.bucket_name("fault");
                    *current.lock() = name.clone();
                    let more = &more;
                    async move {
                        prepare(gateway, &name, start).await;
                        more(gateway, name.clone()).await;
                        if cold {
                            let metadata = gateway.state.buckets.bucket_metadata_sys.read().clone().expect("bucket metadata system");
                            metadata.remove_entries(&[name]);
                        }
                    }
                },
                || {
                    let request = build(&current.lock());
                    request.send(gateway)
                },
            )
            .await;
        assert_complete(&replies, what);
        replies
    }
}

/// How many of the replies are an error.
fn failures(replies: &[Reply]) -> usize {
    replies.iter().filter(|reply| !reply.status.is_success()).count()
}

#[test]
fn a_bucket_that_cannot_be_made_or_removed_says_so() {
    run(async {
        let site = site().await;
        for cold in [false, true] {
            site.cold.set(cold);
            let made = site.sweep("create bucket", Start::Nothing, |name| Req::put(name)).await;
            assert!(failures(&made) >= 1, "a failed storage call fails the creation");
            let region = site.sweep("create bucket with a location", Start::Nothing, |name| {
                Req::put(name).body("<CreateBucketConfiguration><LocationConstraint>us-east-1</LocationConstraint></CreateBucketConfiguration>")
            });
            assert!(failures(&region.await) >= 1);
            let locked = site.sweep("create locked bucket", Start::Nothing, |name| Req::put(name).header("x-amz-bucket-object-lock-enabled", "true")).await;
            assert!(failures(&locked) >= 1);
            let removed = site.sweep("delete bucket", Start::Bucket, |name| Req::delete(name)).await;
            assert!(failures(&removed) >= 1);
            site.sweep("head bucket", Start::Bucket, |name| Req::head(name)).await;
            site.sweep("list buckets", Start::Bucket, |_| Req::get("")).await;
            site.sweep("bucket location", Start::Bucket, |name| Req::get(name).query("location", "")).await;
            site.sweep("bucket acl", Start::Bucket, |name| Req::get(name).query("acl", "")).await;
        }
    });
}

#[test]
fn bucket_configuration_survives_a_failing_storage_call() {
    run(async {
        let site = site().await;
        for cold in [false, true] {
            site.cold.set(cold);
            for (what, query, document, md5) in [
                ("versioning", "versioning", VERSIONING_ON, false),
                ("tagging", "tagging", TAGS, false),
                ("cors", "cors", CORS, true),
                ("lifecycle", "lifecycle", LIFECYCLE, true),
                ("encryption", "encryption", ENCRYPTION, false),
                ("notification", "notification", NOTIFICATION, false),
            ] {
                let put = site
                    .sweep(&format!("put {what}"), Start::Bucket, |name| {
                        let request = Req::put(name).query(query, "").body(document);
                        if md5 { request.with_md5() } else { request }
                    })
                    .await;
                assert!(failures(&put) >= 1, "put {what}");
                let stored = move |gateway: &'static Gateway, name: String| -> BoxFuture<'static, ()> {
                    Box::pin(async move {
                        let request = Req::put(&name).query(query, "").body(document);
                        let request = if md5 { request.with_md5() } else { request };
                        assert_eq!(request.send(gateway).await.status, StatusCode::OK);
                    })
                };
                site.sweep_with(&format!("get {what}"), Start::Bucket, |gateway, name| stored(gateway, name), |name| Req::get(name).query(query, "")).await;
                if what != "versioning" && what != "notification" {
                    site.sweep_with(&format!("delete {what}"), Start::Bucket, |gateway, name| stored(gateway, name), |name| Req::delete(name).query(query, "")).await;
                }
            }
            let locked = site.sweep("put object lock configuration", Start::Locked, |name| Req::put(name).query("object-lock", "").body(LOCK).with_md5()).await;
            assert!(failures(&locked) >= 1);
            site.sweep("get object lock configuration", Start::Locked, |name| Req::get(name).query("object-lock", "")).await;
            let policy = |name: &str| {
                format!(r#"{{"Version":"2012-10-17","Statement":[{{"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::{name}/*"]}}]}}"#)
            };
            site.sweep("put policy", Start::Bucket, |name| Req::put(name).query("policy", "").body(policy(name))).await;
            for query in ["policy", "policyStatus", "replication"] {
                site.sweep(&format!("get {query}"), Start::Bucket, |name| Req::get(name).query(query, "")).await;
            }
            site.sweep("delete policy", Start::Bucket, |name| Req::delete(name).query("policy", "")).await;
            site.sweep("delete replication", Start::Bucket, |name| Req::delete(name).query("replication", "")).await;
        }
    });
}

#[test]
fn objects_are_written_and_read_through_failing_storage_calls() {
    run(async {
        let site = site().await;
        for cold in [false, true] {
            site.cold.set(cold);
            for start in [Start::Bucket, Start::Versioned] {
                let put = site.sweep("put", start, |name| Req::put(&format!("{name}/new")).body("some data")).await;
                assert!(failures(&put) >= 1);
                site.sweep("put with metadata and tags", start, |name| {
                    Req::put(&format!("{name}/new")).header("x-amz-meta-owner", "alice").header("x-amz-tagging", "a=b").header("Content-Type", "text/plain").body("some data")
                })
                .await;
                site.sweep("put over an object", start, |name| Req::put(&format!("{name}/obj")).body("again")).await;
                site.sweep("streaming put", start, |name| {
                    Req::put(&format!("{name}/new")).signing(super::request::Signing::Streaming { chunk: 8, tamper: false }).body("streamed data of some size")
                })
                .await;
                site.sweep("encrypted put", start, |name| Req::put(&format!("{name}/new")).header("x-amz-server-side-encryption", "AES256").body("secret")).await;
                site.sweep("kms put", start, |name| {
                    Req::put(&format!("{name}/new")).header("x-amz-server-side-encryption", "aws:kms").header("x-amz-server-side-encryption-aws-kms-key-id", "gateway-key").body("secret")
                })
                .await;
                for (what, build) in [
                    ("get", Req::get as fn(&str) -> Req),
                    ("head", Req::head as fn(&str) -> Req),
                ] {
                    site.sweep_with(what, Start::Nothing, |gateway, name| Box::pin(async move { prepare(gateway, &name, Start::Versioned).await }), |name| build(&format!("{name}/obj"))).await;
                }
                site.sweep_with("get a range", Start::Nothing, |gateway, name| Box::pin(async move { prepare(gateway, &name, Start::Versioned).await }), |name| {
                    Req::get(&format!("{name}/obj")).header("Range", "bytes=2-5")
                })
                .await;
                site.sweep_with("get with checksums", Start::Nothing, |gateway, name| Box::pin(async move { prepare(gateway, &name, Start::Versioned).await }), |name| {
                    Req::get(&format!("{name}/obj")).header("x-amz-checksum-mode", "ENABLED").query("response-content-type", "text/csv")
                })
                .await;
                site.sweep("delete", start, |name| Req::delete(&format!("{name}/obj"))).await;
            }
            let removed = site.sweep("delete of a version", Start::Versioned, |name| Req::delete(&format!("{name}/obj")).query("versionId", "null")).await;
            assert!(!removed.is_empty());
            site.sweep("list", Start::Versioned, |name| Req::get(name)).await;
            site.sweep("list v2", Start::Versioned, |name| Req::get(name).query("list-type", "2").query("delimiter", "/")).await;
            site.sweep("list versions", Start::Versioned, |name| Req::get(name).query("versions", "")).await;
            site.sweep("list uploads", Start::Versioned, |name| Req::get(name).query("uploads", "")).await;
        }
    });
}

#[test]
fn a_failed_write_leaves_no_object_behind() {
    run(async {
        let site = site().await;
        let name = site.gateway.bucket_name("failed-write");
        prepare(site.gateway, &name, Start::Bucket).await;
        site.faulty.fail("put_object");
        let failed = Req::put(&format!("{name}/never")).body("data").send(site.gateway).await;
        assert_eq!(failed.status, StatusCode::INTERNAL_SERVER_ERROR, "{}", failed.shown());
        site.faulty.heal("put_object");
        let absent = Req::head(&format!("{name}/never")).send(site.gateway).await;
        assert_eq!(absent.status, StatusCode::NOT_FOUND, "{}", absent.shown());
        let listed = Req::get(&name).send(site.gateway).await;
        assert!(!listed.text().contains("never"), "{}", listed.shown());
    });
}

#[test]
fn copies_and_multipart_uploads_survive_failing_storage_calls() {
    run(async {
        let site = site().await;
        for cold in [false, true] {
            site.cold.set(cold);
            for start in [Start::Bucket, Start::Versioned] {
                let seeded = move |gateway: &'static Gateway, name: String| -> BoxFuture<'static, ()> { Box::pin(async move { prepare(gateway, &name, Start::Versioned).await }) };
                let _ = start;
                let copy = site
                    .sweep_with("copy", Start::Nothing, |gateway, name| seeded(gateway, name), |name| {
                        Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/obj"))
                    })
                    .await;
                assert!(failures(&copy) >= 1);
                site.sweep_with("copy with new metadata", Start::Nothing, |gateway, name| seeded(gateway, name), |name| {
                    Req::put(&format!("{name}/copy"))
                        .header("x-amz-copy-source", &format!("/{name}/obj"))
                        .header("x-amz-metadata-directive", "REPLACE")
                        .header("x-amz-tagging-directive", "REPLACE")
                        .header("x-amz-tagging", "a=b")
                        .header("x-amz-meta-new", "1")
                })
                .await;
                site.sweep_with("copy onto itself", Start::Nothing, |gateway, name| seeded(gateway, name), |name| {
                    Req::put(&format!("{name}/obj")).header("x-amz-copy-source", &format!("/{name}/obj")).header("x-amz-metadata-directive", "REPLACE").header("x-amz-meta-new", "1")
                })
                .await;
                site.sweep_with("copy of a version", Start::Nothing, |gateway, name| seeded(gateway, name), |name| {
                    Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/obj?versionId=null"))
                })
                .await;
            }
            site.sweep("create upload", Start::Bucket, |name| Req::post(&format!("{name}/big")).query("uploads", "")).await;
            let started = move |gateway: &'static Gateway, name: String| -> BoxFuture<'static, ()> {
                Box::pin(async move {
                    prepare(gateway, &name, Start::Bucket).await;
                    let upload = Req::post(&format!("{name}/big")).query("uploads", "").send(gateway).await;
                    let id = upload.element("UploadId").expect("an upload id");
                    UPLOADS.lock().insert(name, id);
                })
            };
            let upload_of = |name: &str| UPLOADS.lock().get(name).cloned().unwrap_or_default();
            site.sweep_with("upload part", Start::Nothing, |gateway, name| started(gateway, name), |name| {
                Req::put(&format!("{name}/big")).query("partNumber", "1").query("uploadId", &upload_of(name)).body("part data")
            })
            .await;
            site.sweep_with("list parts", Start::Nothing, |gateway, name| started(gateway, name), |name| {
                Req::get(&format!("{name}/big")).query("uploadId", &upload_of(name))
            })
            .await;
            site.sweep_with("abort upload", Start::Nothing, |gateway, name| started(gateway, name), |name| {
                Req::delete(&format!("{name}/big")).query("uploadId", &upload_of(name))
            })
            .await;
            site.sweep_with("copy a part", Start::Nothing, |gateway, name| started(gateway, name), |name| {
                Req::put(&format!("{name}/big")).query("partNumber", "1").query("uploadId", &upload_of(name)).header("x-amz-copy-source", &format!("/{name}/big"))
            })
            .await;
            let with_part = move |gateway: &'static Gateway, name: String| -> BoxFuture<'static, ()> {
                Box::pin(async move {
                    started(gateway, name.clone()).await;
                    let id = UPLOADS.lock().get(&name).cloned().unwrap_or_default();
                    let part = Req::put(&format!("{name}/big")).query("partNumber", "1").query("uploadId", &id).body("part data").send(gateway).await;
                    PARTS.lock().insert(name, part.header("etag").to_string());
                })
            };
            let complete = site
                .sweep_with("complete upload", Start::Nothing, |gateway, name| with_part(gateway, name), |name| {
                    let etag = PARTS.lock().get(name).cloned().unwrap_or_default();
                    Req::post(&format!("{name}/big"))
                        .query("uploadId", &upload_of(name))
                        .body(format!("<CompleteMultipartUpload><Part><PartNumber>1</PartNumber><ETag>{etag}</ETag></Part></CompleteMultipartUpload>"))
                })
                .await;
            assert!(failures(&complete) >= 1);
        }
    });
}

static UPLOADS: std::sync::LazyLock<parking_lot::Mutex<std::collections::HashMap<String, String>>> = std::sync::LazyLock::new(Default::default);
static PARTS: std::sync::LazyLock<parking_lot::Mutex<std::collections::HashMap<String, String>>> = std::sync::LazyLock::new(Default::default);

#[test]
fn object_configuration_survives_a_failing_storage_call() {
    run(async {
        let site = site().await;
        for cold in [false, true] {
            site.cold.set(cold);
            let tagged = move |gateway: &'static Gateway, name: String| -> BoxFuture<'static, ()> {
                Box::pin(async move {
                    prepare(gateway, &name, Start::Versioned).await;
                    let put = Req::put(&format!("{name}/obj")).query("tagging", "").body(TAGS).send(gateway).await;
                    assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
                })
            };
            let versioned = move |gateway: &'static Gateway, name: String| -> BoxFuture<'static, ()> { Box::pin(async move { prepare(gateway, &name, Start::Versioned).await }) };
            let locked = move |gateway: &'static Gateway, name: String| -> BoxFuture<'static, ()> { Box::pin(async move { prepare(gateway, &name, Start::Locked).await }) };
            let put_tags = site.sweep_with("put tagging", Start::Nothing, |gateway, name| versioned(gateway, name), |name| Req::put(&format!("{name}/obj")).query("tagging", "").body(TAGS)).await;
            assert!(failures(&put_tags) >= 1);
            site.sweep_with("get tagging", Start::Nothing, |gateway, name| tagged(gateway, name), |name| Req::get(&format!("{name}/obj")).query("tagging", "")).await;
            site.sweep_with("delete tagging", Start::Nothing, |gateway, name| tagged(gateway, name), |name| Req::delete(&format!("{name}/obj")).query("tagging", "")).await;
            site.sweep_with("get acl", Start::Nothing, |gateway, name| versioned(gateway, name), |name| Req::get(&format!("{name}/obj")).query("acl", "")).await;
            site.sweep_with("attributes", Start::Nothing, |gateway, name| versioned(gateway, name), |name| {
                Req::get(&format!("{name}/obj")).query("attributes", "").header("x-amz-object-attributes", "ETag,ObjectSize,StorageClass,Checksum,ObjectParts")
            })
            .await;
            let retained = site
                .sweep_with("put retention", Start::Nothing, |gateway, name| locked(gateway, name), |name| Req::put(&format!("{name}/obj")).query("retention", "").body(RETENTION).with_md5())
                .await;
            assert!(failures(&retained) >= 1);
            site.sweep_with("get retention", Start::Nothing, |gateway, name| locked(gateway, name), |name| Req::get(&format!("{name}/obj")).query("retention", "")).await;
            site.sweep_with("put legal hold", Start::Nothing, |gateway, name| locked(gateway, name), |name| Req::put(&format!("{name}/obj")).query("legal-hold", "").body(HOLD).with_md5()).await;
            site.sweep_with("get legal hold", Start::Nothing, |gateway, name| locked(gateway, name), |name| Req::get(&format!("{name}/obj")).query("legal-hold", "")).await;
            site.sweep_with("put with retention", Start::Nothing, |gateway, name| locked(gateway, name), |name| {
                Req::put(&format!("{name}/new"))
                    .header("x-amz-object-lock-mode", "GOVERNANCE")
                    .header("x-amz-object-lock-retain-until-date", "2037-01-01T00:00:00.000Z")
                    .header("x-amz-object-lock-legal-hold", "ON")
                    .body("held")
            })
            .await;
            site.sweep_with("delete under governance", Start::Nothing, |gateway, name| locked(gateway, name), |name| {
                Req::delete(&format!("{name}/obj")).header("x-amz-bypass-governance-retention", "true")
            })
            .await;
            let many = site
                .sweep_with("delete many", Start::Nothing, |gateway, name| versioned(gateway, name), |name| {
                    Req::post(name)
                        .query("delete", "")
                        .body("<Delete><Object><Key>obj</Key></Object><Object><Key>other</Key></Object><Object><Key>absent</Key></Object></Delete>")
                        .with_md5()
                })
                .await;
            assert!(!many.is_empty());
            site.sweep_with("select", Start::Nothing, |gateway, name| Box::pin(async move {
                prepare(gateway, &name, Start::Bucket).await;
                let put = Req::put(&format!("{name}/data.csv")).body("a,b\n1,2\n3,4\n").send(gateway).await;
                assert_eq!(put.status, StatusCode::OK);
            }), |name| {
                Req::post(&format!("{name}/data.csv")).query("select", "").query("select-type", "2").body(
                    "<SelectObjectContentRequest><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><CSV><FileHeaderInfo>USE</FileHeaderInfo></CSV></InputSerialization><OutputSerialization><CSV/></OutputSerialization></SelectObjectContentRequest>",
                )
            })
            .await;
        }
    });
}
