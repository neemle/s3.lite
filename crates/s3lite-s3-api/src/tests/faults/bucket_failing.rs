use crate::tests::{Gateway, Reply, Req, Setup, run};
use futures::future::BoxFuture;
use http::StatusCode;
use crate::tests::faults::constants::{CORS, ENCRYPTION, LIFECYCLE, LOCK, NOTIFICATION, TAGS, VERSIONING_ON};
use crate::tests::faults::site::Site;
use crate::tests::faults::start::Start;

pub(super) async fn site() -> Site {
    site_with(Setup::full()).await
}

/// A server of the given set up whose object layer fails where it is told to.
pub(super) async fn site_with(setup: Setup) -> Site {
    let gateway: &'static Gateway = Box::leak(Box::new(Gateway::start(Setup { faulty: true, ..setup }).await));
    let faulty = gateway.faulty.clone().expect("the object layer of the gateway is a faulty one");
    Site { gateway, faulty, cold: std::cell::Cell::new(false) }
}

pub(super) async fn prepare(gateway: &Gateway, name: &str, start: Start) {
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
pub(super) fn assert_complete(replies: &[Reply], what: &str) {
    for reply in replies {
        if reply.status.is_success() {
            continue;
        }
        assert!(!reply.error_code().is_empty(), "{what}: an error document names its code: {}", reply.shown());
        assert!(reply.element("RequestId").is_some_and(|id| !id.is_empty()), "{what}: the error names the request: {}", reply.shown());
    }
}

/// How many of the replies are an error.
pub(super) fn failures(replies: &[Reply]) -> usize {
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
                    Req::put(&format!("{name}/new")).signing(super::super::request::Signing::Streaming { chunk: 8, tamper: false }).body("streamed data of some size")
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
