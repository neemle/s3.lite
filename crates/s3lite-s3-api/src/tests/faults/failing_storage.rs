use crate::tests::{FaultyObjects, Gateway, Reply, Req, Setup, run};
use futures::future::BoxFuture;
use http::StatusCode;
use std::sync::Arc;
use crate::tests::faults::constants::{HOLD, PARTS, RETENTION, TAGS, UPLOADS};
use crate::tests::faults::bucket_failing::{failures, prepare, site};
use crate::tests::faults::start::Start;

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
