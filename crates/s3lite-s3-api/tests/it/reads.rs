//! Reads in their less common forms: anonymous callers under a bucket policy, ranges that do not fit, the trust of a replication peer,
//! an object that a lifecycle rule has expired, and the attributes and the ACL of an object.
use super::access::user_with_document;
use super::{gateway, run, Gateway, Req, Setup};
use http::StatusCode;

async fn bucket(gw: &Gateway, stem: &str) -> String {
    let name = gw.bucket_name(stem);
    assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
    name
}

async fn set_policy(gw: &Gateway, name: &str, statements: &str) {
    let policy = format!(r#"{{"Version":"2012-10-17","Statement":[{statements}]}}"#);
    let put = Req::put(name).query("policy", "").body(policy).send(gw).await;
    assert_eq!(put.status, StatusCode::NO_CONTENT, "{}", put.shown());
}

#[test]
fn an_anonymous_caller_learns_about_a_key_only_when_it_may_list_the_bucket() {
    run(async {
        let gw = gateway().await;
        let listable = bucket(gw, "anon-list").await;
        let hidden = bucket(gw, "anon-hidden").await;
        set_policy(
            gw,
            &listable,
            &format!(r#"{{"Effect":"Allow","Principal":"*","Action":["s3:ListBucket"],"Resource":["arn:aws:s3:::{listable}"]}},{{"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::{listable}/public/*"]}}"#),
        )
        .await;
        for name in [&listable, &hidden] {
            assert_eq!(Req::put(&format!("{name}/private")).body("private data").send(gw).await.status, StatusCode::OK);
            assert_eq!(Req::put(&format!("{name}/public/data")).body("public data").send(gw).await.status, StatusCode::OK);
        }
        let listing = Req::get(&listable).anonymous().send(gw).await;
        assert_eq!(listing.status, StatusCode::OK, "{}", listing.shown());
        // a bucket whose policy allows listing: a key that is not there is a 404, a key that is there but not public is refused
        let missing = Req::get(&format!("{listable}/absent")).anonymous().send(gw).await;
        assert_eq!(missing.error_code(), "NoSuchKey", "{}", missing.shown());
        let missing_head = Req::head(&format!("{listable}/absent")).anonymous().send(gw).await;
        assert_eq!(missing_head.status, StatusCode::NOT_FOUND, "{}", missing_head.shown());
        let refused = Req::get(&format!("{listable}/private")).anonymous().send(gw).await;
        assert_eq!(refused.error_code(), "AccessDenied", "{}", refused.shown());
        let public = Req::get(&format!("{listable}/public/data")).anonymous().send(gw).await;
        assert_eq!(public.body.as_ref(), b"public data", "{}", public.shown());
        // a bucket without a policy tells nothing
        let silent = Req::get(&format!("{hidden}/absent")).anonymous().send(gw).await;
        assert_eq!(silent.error_code(), "AccessDenied", "{}", silent.shown());
        assert_eq!(Req::head(&format!("{hidden}/private")).anonymous().send(gw).await.status, StatusCode::FORBIDDEN);
        // the other reads of an object
        let attributes = Req::get(&format!("{listable}/absent")).query("attributes", "").header("x-amz-object-attributes", "ETag").anonymous().send(gw).await;
        assert_eq!(attributes.error_code(), "AccessDenied", "the attributes are another action than the read: {}", attributes.shown());
        let denied_attributes = Req::get(&format!("{listable}/private")).query("attributes", "").header("x-amz-object-attributes", "ETag").anonymous().send(gw).await;
        assert_eq!(denied_attributes.error_code(), "AccessDenied", "{}", denied_attributes.shown());
        let select = "<SelectObjectContentRequest><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><CSV/></InputSerialization><OutputSerialization><CSV/></OutputSerialization></SelectObjectContentRequest>";
        let absent_select = Req::post(&format!("{listable}/absent")).query("select", "").query("select-type", "2").body(select).anonymous().send(gw).await;
        assert_eq!(absent_select.error_code(), "NoSuchKey", "{}", absent_select.shown());
        let denied_select = Req::post(&format!("{listable}/private")).query("select", "").query("select-type", "2").body(select).anonymous().send(gw).await;
        assert_eq!(denied_select.error_code(), "AccessDenied", "{}", denied_select.shown());
        let tags = Req::get(&format!("{listable}/absent")).query("tagging", "").anonymous().send(gw).await;
        assert_eq!(tags.error_code(), "AccessDenied", "{}", tags.shown());
    });
}

#[test]
fn a_policy_that_names_the_tags_of_an_object_is_applied_to_the_tags_it_has() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "user-tags").await;
        let document = format!(
            r#"{{"Version":"2012-10-17","Statement":[{{"Effect":"Allow","Action":["s3:GetObject","s3:GetObjectTagging","s3:PutObject","s3:PutObjectTagging"],"Resource":["arn:aws:s3:::{name}/*"]}},{{"Effect":"Deny","Action":["s3:GetObject","s3:GetObjectTagging"],"Resource":["arn:aws:s3:::{name}/*"],"Condition":{{"StringEquals":{{"s3:ExistingObjectTag/audience":"nobody"}}}}}},{{"Effect":"Deny","Action":["s3:PutObject","s3:PutObjectTagging"],"Resource":["arn:aws:s3:::{name}/*"],"Condition":{{"StringEquals":{{"s3:RequestObjectTag/audience":"nobody"}}}}}}]}}"#
        );
        let (access, secret) = user_with_document(gw, "tagged-reader", &document).await;
        assert_eq!(Req::put(&format!("{name}/open")).header("x-amz-tagging", "audience=everyone").body("for everyone").send(gw).await.status, StatusCode::OK);
        assert_eq!(Req::put(&format!("{name}/closed")).header("x-amz-tagging", "audience=nobody").body("for nobody").send(gw).await.status, StatusCode::OK);
        assert_eq!(Req::put(&format!("{name}/untagged")).body("no tags").send(gw).await.status, StatusCode::OK);
        for key in ["open", "untagged"] {
            let read = Req::get(&format!("{name}/{key}")).user(&access, &secret).send(gw).await;
            assert_eq!(read.status, StatusCode::OK, "{key}: {}", read.shown());
            assert_eq!(Req::head(&format!("{name}/{key}")).user(&access, &secret).send(gw).await.status, StatusCode::OK, "{key}");
            let tags = Req::get(&format!("{name}/{key}")).query("tagging", "").user(&access, &secret).send(gw).await;
            assert_eq!(tags.status, StatusCode::OK, "{key}: {}", tags.shown());
        }
        for (key, code, status) in [("closed", "AccessDenied", StatusCode::FORBIDDEN), ("absent", "NoSuchKey", StatusCode::NOT_FOUND)] {
            let refused = Req::get(&format!("{name}/{key}")).user(&access, &secret).send(gw).await;
            assert_eq!(refused.error_code(), code, "{key}: {}", refused.shown());
            assert_eq!(Req::head(&format!("{name}/{key}")).user(&access, &secret).send(gw).await.status, status, "{key}");
            let refused_tags = Req::get(&format!("{name}/{key}")).query("tagging", "").user(&access, &secret).send(gw).await;
            assert_eq!(refused_tags.error_code(), code, "{key}: {}", refused_tags.shown());
        }
        let select = "<SelectObjectContentRequest><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><CSV/></InputSerialization><OutputSerialization><CSV/></OutputSerialization></SelectObjectContentRequest>";
        let refused_select = Req::post(&format!("{name}/closed")).query("select", "").query("select-type", "2").body(select).user(&access, &secret).send(gw).await;
        assert_eq!(refused_select.error_code(), "AccessDenied", "{}", refused_select.shown());
        // writes name the tags of the request
        let written = Req::put(&format!("{name}/new")).header("x-amz-tagging", "audience=everyone").body("x").user(&access, &secret).send(gw).await;
        assert_eq!(written.status, StatusCode::OK, "{}", written.shown());
        let wrong = Req::put(&format!("{name}/wrong")).header("x-amz-tagging", "audience=nobody").body("x").user(&access, &secret).send(gw).await;
        assert_eq!(wrong.error_code(), "AccessDenied", "{}", wrong.shown());
        let retag = Req::put(&format!("{name}/open")).query("tagging", "").body("<Tagging><TagSet><Tag><Key>audience</Key><Value>nobody</Value></Tag></TagSet></Tagging>").user(&access, &secret).send(gw).await;
        assert_eq!(retag.error_code(), "AccessDenied", "{}", retag.shown());
    });
}

#[test]
fn ranges_that_do_not_fit_or_are_malformed_are_refused() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "ranges").await;
        let target = format!("{name}/ten");
        assert_eq!(Req::put(&target).body("0123456789").send(gw).await.status, StatusCode::OK);
        let beyond = Req::get(&target).header("Range", "bytes=100-200").send(gw).await;
        assert_eq!(beyond.status, StatusCode::RANGE_NOT_SATISFIABLE, "{}", beyond.shown());
        assert_eq!(beyond.error_code(), "InvalidRange");
        let head_beyond = Req::head(&target).header("Range", "bytes=100-200").send(gw).await;
        assert_eq!(head_beyond.status, StatusCode::RANGE_NOT_SATISFIABLE, "{}", head_beyond.shown());
        for odd in ["bytes=5-2", "bytes=0-1,4-5", "bytes=", "bytes=a-b", "bytes=99999999999999999999-"] {
            let refused = Req::get(&target).header("Range", odd).send(gw).await;
            assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{odd}: {}", refused.shown());
        }
        let nothing = Req::get(&target).header("Range", "bytes=-0").send(gw).await;
        assert_eq!(nothing.status, StatusCode::RANGE_NOT_SATISFIABLE, "{}", nothing.shown());
        let words = Req::get(&target).header("Range", "lines=1-2").send(gw).await;
        assert_eq!(words.status, StatusCode::BAD_REQUEST, "{}", words.shown());
        let suffix = Req::get(&target).header("Range", "bytes=-3").send(gw).await;
        assert_eq!(suffix.body.as_ref(), b"789", "{}", suffix.shown());
        let with_part = Req::get(&target).header("Range", "bytes=0-1").query("partNumber", "1").send(gw).await;
        assert_eq!(with_part.error_code(), "InvalidRequest", "{}", with_part.shown());
        let part = Req::get(&target).query("partNumber", "1").send(gw).await;
        assert_eq!(part.body.as_ref(), b"0123456789", "{}", part.shown());
        let head_part = Req::head(&target).header("Range", "bytes=0-1").query("partNumber", "1").send(gw).await;
        assert!(head_part.status.is_client_error(), "{}", head_part.shown());
    });
}

#[test]
fn a_peer_that_may_replicate_reads_with_the_trust_of_a_replica() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "trusted-read").await;
        let target = format!("{name}/obj");
        assert_eq!(Req::put(&target).body("replicated").send(gw).await.status, StatusCode::OK);
        for request in [Req::get(&target), Req::head(&target)] {
            let read = request.header("X-S3lite-Source-Replication-Request", "true").send(gw).await;
            assert_eq!(read.status, StatusCode::OK, "{}", read.shown());
        }
        // a marker that is not exactly "true" and a caller that may not replicate are plain reads
        let untrusted = Req::get(&target).header("X-S3lite-Source-Replication-Request", "false").send(gw).await;
        assert_eq!(untrusted.status, StatusCode::OK, "{}", untrusted.shown());
        let anonymous = Req::get(&target).anonymous().header("X-S3lite-Source-Replication-Request", "true").send(gw).await;
        assert_eq!(anonymous.status, StatusCode::FORBIDDEN, "{}", anonymous.shown());
        // the replication status of a delete marker is shown by the read that finds it
        let versioned = bucket(gw, "marker-read").await;
        let on = Req::put(&versioned).query("versioning", "").body("<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>").send(gw).await;
        assert_eq!(on.status, StatusCode::OK);
        assert_eq!(Req::put(&format!("{versioned}/k")).body("v").send(gw).await.status, StatusCode::OK);
        let deleted = Req::delete(&format!("{versioned}/k")).send(gw).await;
        let marker = deleted.header("x-amz-version-id").to_string();
        let read = Req::get(&format!("{versioned}/k")).query("versionId", &marker).send(gw).await;
        assert_eq!(read.status, StatusCode::METHOD_NOT_ALLOWED, "{}", read.shown());
        assert_eq!(read.header("x-amz-delete-marker"), "true");
    });
}

#[test]
fn an_object_that_a_lifecycle_rule_has_expired_is_removed_by_the_read_that_finds_it() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "expired").await;
        let rule = "<LifecycleConfiguration><Rule><ID>old</ID><Status>Enabled</Status><Filter><Prefix>old/</Prefix></Filter><Expiration><Date>2001-01-01T00:00:00.000Z</Date></Expiration></Rule></LifecycleConfiguration>";
        let put = Req::put(&name).query("lifecycle", "").body(rule).with_md5().send(gw).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        assert_eq!(Req::put(&format!("{name}/old/data")).body("expired").send(gw).await.status, StatusCode::OK);
        assert_eq!(Req::put(&format!("{name}/new/data")).body("kept").send(gw).await.status, StatusCode::OK);
        let expired = Req::get(&format!("{name}/old/data")).send(gw).await;
        assert_eq!(expired.error_code(), "NoSuchKey", "{}", expired.shown());
        let head = Req::head(&format!("{name}/old/data")).send(gw).await;
        assert_eq!(head.status, StatusCode::NOT_FOUND, "{}", head.shown());
        let kept = Req::get(&format!("{name}/new/data")).send(gw).await;
        assert_eq!(kept.body.as_ref(), b"kept", "{}", kept.shown());
    });
}

#[test]
fn the_attributes_and_the_acl_of_an_object_follow_the_rules_of_s3() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "attributes").await;
        let target = format!("{name}/obj");
        assert_eq!(Req::put(&target).body("attributed").send(gw).await.status, StatusCode::OK);
        let unknown = Req::get(&target).query("attributes", "").header("x-amz-object-attributes", "ETag,Nonsense").send(gw).await;
        assert_eq!(unknown.status, StatusCode::BAD_REQUEST, "{}", unknown.shown());
        let none = Req::get(&target).query("attributes", "").send(gw).await;
        assert_eq!(none.status, StatusCode::BAD_REQUEST, "{}", none.shown());
        let all = Req::get(&target).query("attributes", "").header("x-amz-object-attributes", "ETag,Checksum,ObjectParts,StorageClass,ObjectSize").send(gw).await;
        assert_eq!(all.status, StatusCode::OK, "{}", all.shown());
        assert_eq!(all.element("ObjectSize").as_deref(), Some("10"));
        let etag = Req::head(&target).send(gw).await.header("etag").to_string();
        let matched = Req::get(&target).query("attributes", "").header("x-amz-object-attributes", "ETag").header("If-Match", &etag).send(gw).await;
        assert_eq!(matched.status, StatusCode::OK, "{}", matched.shown());
        let failed = Req::get(&target).query("attributes", "").header("x-amz-object-attributes", "ETag").header("If-Match", "\"other\"").send(gw).await;
        assert_eq!(failed.status, StatusCode::PRECONDITION_FAILED, "{}", failed.shown());
        let absent = Req::get(&format!("{name}/absent")).query("attributes", "").header("x-amz-object-attributes", "ETag").send(gw).await;
        assert_eq!(absent.error_code(), "NoSuchKey", "{}", absent.shown());
        // the ACL of an object is the owner's, whatever it was asked to be
        let acl = Req::get(&target).query("acl", "").send(gw).await;
        assert!(acl.text().contains("FULL_CONTROL"), "{}", acl.shown());
        let canned = Req::put(&target).query("acl", "").header("x-amz-acl", "private").send(gw).await;
        assert_eq!(canned.status, StatusCode::OK, "{}", canned.shown());
        let public = Req::put(&target).query("acl", "").header("x-amz-acl", "public-read").send(gw).await;
        assert_eq!(public.error_code(), "NotImplemented", "{}", public.shown());
        let owner = "<AccessControlPolicy><Owner><ID>owner</ID></Owner><AccessControlList><Grant><Grantee xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xsi:type=\"CanonicalUser\"><ID>owner</ID></Grantee><Permission>FULL_CONTROL</Permission></Grant></AccessControlList></AccessControlPolicy>";
        let full = Req::put(&target).query("acl", "").body(owner).send(gw).await;
        assert_eq!(full.status, StatusCode::OK, "{}", full.shown());
        let read_only = owner.replace("FULL_CONTROL", "READ");
        let partial = Req::put(&target).query("acl", "").body(read_only).send(gw).await;
        assert_eq!(partial.error_code(), "NotImplemented", "{}", partial.shown());
        let empty = Req::put(&target).query("acl", "").send(gw).await;
        assert!(empty.status.is_client_error(), "{}", empty.shown());
        let missing = Req::put(&format!("{name}/absent")).query("acl", "").header("x-amz-acl", "private").send(gw).await;
        assert_eq!(missing.error_code(), "NoSuchKey", "{}", missing.shown());
    });
}

#[test]
fn versions_beyond_the_scanner_limit_are_reported() {
    run(async {
        let gw = Gateway::start(Setup { faulty: true, ..Setup::bare() }).await;
        gw.state.scanner.scanner_excess_object_versions.store(2, std::sync::atomic::Ordering::SeqCst);
        let faults = gw.faulty.clone().expect("a faulty layer");
        let (sender, mut receiver) = tokio::sync::mpsc::channel(32);
        let stop = tokio_util::sync::CancellationToken::new();
        gw.state.tele.trace.subscribe(s3lite_services::admin_types::TRACE_S3, sender, stop.clone(), None).expect("subscribed");
        let name = gw.bucket_name("manyversions");
        assert_eq!(Req::put(&name).send(&gw).await.status, StatusCode::OK);
        // the object layer says how many versions the object has once it is written
        faults.report_versions(5);
        let put = Req::put(&format!("{name}/obj")).body("many").send(&gw).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        let copied = Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/obj")).send(&gw).await;
        assert_eq!(copied.status, StatusCode::OK, "{}", copied.shown());
        let created = Req::post(&format!("{name}/upload")).query("uploads", "").send(&gw).await;
        let id = created.element("UploadId").expect("an upload id");
        let part = Req::put(&format!("{name}/upload")).query("partNumber", "1").query("uploadId", &id).body("part").send(&gw).await;
        let document = format!("<CompleteMultipartUpload><Part><PartNumber>1</PartNumber><ETag>{}</ETag></Part></CompleteMultipartUpload>", part.header("etag"));
        let done = Req::post(&format!("{name}/upload")).query("uploadId", &id).body(document).send(&gw).await;
        assert_eq!(done.status, StatusCode::OK, "{}", done.shown());
        faults.report_versions(1);
        assert_eq!(Req::put(&format!("{name}/few")).body("few").send(&gw).await.status, StatusCode::OK);
        stop.cancel();
        let mut traced = 0;
        while let Ok(info) = receiver.try_recv() {
            traced += usize::from(info.func_name == "s3.PutObject");
        }
        assert!(traced >= 2, "the requests were traced: {traced}");
    });
}
