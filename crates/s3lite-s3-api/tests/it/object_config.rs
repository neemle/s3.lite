//! Object sub-resources: tagging, ACL, attributes, retention and legal hold, restore, copy and the batch delete.
use super::{gateway, run, Gateway, Req};
use http::StatusCode;

async fn bucket(gw: &Gateway, stem: &str) -> String {
    let name = gw.bucket_name(stem);
    assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
    name
}

async fn locked_bucket(gw: &Gateway, stem: &str) -> String {
    let name = gw.bucket_name(stem);
    let created = Req::put(&name).header("x-amz-bucket-object-lock-enabled", "true").send(gw).await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.shown());
    name
}

#[test]
fn object_tags_are_replaced_read_and_removed() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "otag").await;
        let target = format!("{name}/obj");
        assert_eq!(Req::put(&target).body("x").send(gw).await.status, StatusCode::OK);
        let none = Req::get(&target).query("tagging", "").send(gw).await;
        assert_eq!(none.status, StatusCode::OK, "{}", none.shown());
        let document = "<Tagging><TagSet><Tag><Key>a</Key><Value>1</Value></Tag><Tag><Key>b</Key><Value>2</Value></Tag></TagSet></Tagging>";
        let put = Req::put(&target).query("tagging", "").body(document).send(gw).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        let got = Req::get(&target).query("tagging", "").send(gw).await;
        assert!(got.text().contains("<Key>a</Key><Value>1</Value>") && got.text().contains("<Key>b</Key>"), "{}", got.shown());
        let invalid = "<Tagging><TagSet><Tag><Key>a</Key><Value>1</Value></Tag><Tag><Key>a</Key><Value>2</Value></Tag></TagSet></Tagging>";
        let bad = Req::put(&target).query("tagging", "").body(invalid).send(gw).await;
        assert!(bad.status.is_client_error(), "{}", bad.shown());
        let gone = Req::delete(&target).query("tagging", "").send(gw).await;
        assert_eq!(gone.status, StatusCode::NO_CONTENT, "{}", gone.shown());
        assert!(!Req::get(&target).query("tagging", "").send(gw).await.text().contains("<Key>"));
        let absent = Req::get(&format!("{name}/absent")).query("tagging", "").send(gw).await;
        assert_eq!(absent.error_code(), "NoSuchKey", "{}", absent.shown());
        let absent_put = Req::put(&format!("{name}/absent")).query("tagging", "").body(document).send(gw).await;
        assert_eq!(absent_put.error_code(), "NoSuchKey", "{}", absent_put.shown());
    });
}

#[test]
fn the_object_acl_is_fixed_and_the_attributes_describe_the_object() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "oattr").await;
        let target = format!("{name}/obj");
        assert_eq!(Req::put(&target).body("attributes").send(gw).await.status, StatusCode::OK);
        let acl = Req::get(&target).query("acl", "").send(gw).await;
        assert!(acl.text().contains("FULL_CONTROL"), "{}", acl.shown());
        assert_eq!(Req::put(&target).query("acl", "").header("x-amz-acl", "private").send(gw).await.status, StatusCode::OK);
        assert_eq!(Req::put(&target).query("acl", "").header("x-amz-acl", "public-read").send(gw).await.error_code(), "NotImplemented");
        let attributes = Req::get(&target).query("attributes", "").header("x-amz-object-attributes", "ETag,ObjectSize,StorageClass,Checksum,ObjectParts").send(gw).await;
        assert_eq!(attributes.status, StatusCode::OK, "{}", attributes.shown());
        assert_eq!(attributes.element("ObjectSize").as_deref(), Some("10"), "{}", attributes.shown());
        let nothing_asked = Req::get(&target).query("attributes", "").send(gw).await;
        assert!(nothing_asked.status.is_client_error(), "{}", nothing_asked.shown());
        let unknown = Req::get(&target).query("attributes", "").header("x-amz-object-attributes", "Colour").send(gw).await;
        assert!(unknown.status.is_client_error(), "{}", unknown.shown());
        let absent = Req::get(&format!("{name}/absent")).query("attributes", "").header("x-amz-object-attributes", "ETag").send(gw).await;
        assert_eq!(absent.error_code(), "NoSuchKey", "{}", absent.shown());
    });
}

#[test]
fn retention_and_legal_hold_protect_a_locked_version() {
    run(async {
        let gw = gateway().await;
        let name = locked_bucket(gw, "olock").await;
        let target = format!("{name}/obj");
        let put = Req::put(&target).body("locked").send(gw).await;
        let version = put.header("x-amz-version-id").to_string();
        assert!(!version.is_empty(), "{}", put.shown());
        assert_eq!(Req::get(&target).query("retention", "").send(gw).await.error_code(), "NoSuchObjectLockConfiguration");
        let until = "2037-01-01T00:00:00.000Z";
        let retention = format!("<Retention><Mode>GOVERNANCE</Mode><RetainUntilDate>{until}</RetainUntilDate></Retention>");
        let set = Req::put(&target).query("retention", "").body(retention.clone()).with_md5().send(gw).await;
        assert_eq!(set.status, StatusCode::OK, "{}", set.shown());
        let got = Req::get(&target).query("retention", "").send(gw).await;
        assert_eq!(got.element("Mode").as_deref(), Some("GOVERNANCE"), "{}", got.shown());
        let denied = Req::delete(&target).query("versionId", &version).send(gw).await;
        assert_eq!(denied.status, StatusCode::BAD_REQUEST, "{}", denied.shown());
        let bypass = Req::delete(&target).query("versionId", &version).header("x-amz-bypass-governance-retention", "true").send(gw).await;
        assert_eq!(bypass.status, StatusCode::NO_CONTENT, "{}", bypass.shown());

        let again = Req::put(&target).body("again").send(gw).await;
        let version = again.header("x-amz-version-id").to_string();
        let hold_on = "<LegalHold><Status>ON</Status></LegalHold>";
        let hold = Req::put(&target).query("legal-hold", "").body(hold_on).with_md5().send(gw).await;
        assert_eq!(hold.status, StatusCode::OK, "{}", hold.shown());
        let status = Req::get(&target).query("legal-hold", "").send(gw).await;
        assert_eq!(status.element("Status").as_deref(), Some("ON"), "{}", status.shown());
        let held = Req::delete(&target).query("versionId", &version).send(gw).await;
        assert_eq!(held.status, StatusCode::BAD_REQUEST, "{}", held.shown());
        let off = Req::put(&target).query("legal-hold", "").body("<LegalHold><Status>OFF</Status></LegalHold>").with_md5().send(gw).await;
        assert_eq!(off.status, StatusCode::OK, "{}", off.shown());
        let released = Req::delete(&target).query("versionId", &version).send(gw).await;
        assert_eq!(released.status, StatusCode::NO_CONTENT, "{}", released.shown());

        let invalid = Req::put(&target).query("retention", "").body("<Retention><Mode>FOREVER</Mode></Retention>").with_md5().send(gw).await;
        assert_eq!(invalid.error_code(), "MalformedXML", "{}", invalid.shown());
        let plain = bucket(gw, "onolock").await;
        assert_eq!(Req::put(&format!("{plain}/o")).body("x").send(gw).await.status, StatusCode::OK);
        let refused = Req::put(&format!("{plain}/o")).query("retention", "").body(retention).with_md5().send(gw).await;
        assert_eq!(refused.error_code(), "InvalidRequest", "{}", refused.shown());
        let hold_refused = Req::put(&format!("{plain}/o")).query("legal-hold", "").body(hold_on).with_md5().send(gw).await;
        assert_eq!(hold_refused.error_code(), "InvalidRequest", "{}", hold_refused.shown());
    });
}

#[test]
fn an_object_is_copied_with_its_metadata_or_with_new_metadata() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "copy").await;
        let source = format!("{name}/source");
        let put = Req::put(&source).header("x-amz-meta-origin", "first").header("Content-Type", "text/plain").body("copy me").send(gw).await;
        assert_eq!(put.status, StatusCode::OK);
        let copied = Req::put(&format!("{name}/copy1")).header("x-amz-copy-source", &format!("/{source}")).send(gw).await;
        assert_eq!(copied.status, StatusCode::OK, "{}", copied.shown());
        assert!(copied.text().contains("<CopyObjectResult"), "{}", copied.shown());
        let head = Req::head(&format!("{name}/copy1")).send(gw).await;
        assert_eq!(head.header("x-amz-meta-origin"), "first");
        assert_eq!(head.header("content-type"), "text/plain");
        let replaced = Req::put(&format!("{name}/copy2"))
            .header("x-amz-copy-source", &format!("{source}"))
            .header("x-amz-metadata-directive", "REPLACE")
            .header("x-amz-meta-origin", "second")
            .header("Content-Type", "application/x-new")
            .send(gw)
            .await;
        assert_eq!(replaced.status, StatusCode::OK, "{}", replaced.shown());
        let head = Req::head(&format!("{name}/copy2")).send(gw).await;
        assert_eq!(head.header("x-amz-meta-origin"), "second");
        assert_eq!(head.header("content-type"), "application/x-new");
        let tagged = Req::put(&format!("{name}/copy3"))
            .header("x-amz-copy-source", &format!("/{source}"))
            .header("x-amz-tagging-directive", "REPLACE")
            .header("x-amz-tagging", "k=v")
            .send(gw)
            .await;
        assert_eq!(tagged.status, StatusCode::OK, "{}", tagged.shown());
        assert!(Req::get(&format!("{name}/copy3")).query("tagging", "").send(gw).await.text().contains("<Key>k</Key>"));

        let onto_itself = Req::put(&source).header("x-amz-copy-source", &format!("/{source}")).send(gw).await;
        assert_eq!(onto_itself.error_code(), "InvalidRequest", "{}", onto_itself.shown());
        let onto_itself_ok = Req::put(&source).header("x-amz-copy-source", &format!("/{source}")).header("x-amz-metadata-directive", "REPLACE").send(gw).await;
        assert_eq!(onto_itself_ok.status, StatusCode::OK, "{}", onto_itself_ok.shown());
        let missing = Req::put(&format!("{name}/copy4")).header("x-amz-copy-source", &format!("/{name}/absent")).send(gw).await;
        assert_eq!(missing.error_code(), "NoSuchKey", "{}", missing.shown());
        let malformed = Req::put(&format!("{name}/copy5")).header("x-amz-copy-source", "").send(gw).await;
        assert!(malformed.status.is_client_error() || malformed.status == StatusCode::OK);
        let bad_source = Req::put(&format!("{name}/copy6")).header("x-amz-copy-source", "just-a-bucket").send(gw).await;
        assert_eq!(bad_source.error_code(), "InvalidArgument", "{}", bad_source.shown());
        let bad_directive = Req::put(&format!("{name}/copy7")).header("x-amz-copy-source", &format!("/{source}")).header("x-amz-metadata-directive", "MERGE").send(gw).await;
        assert!(bad_directive.status.is_client_error(), "{}", bad_directive.shown());
        let precondition = Req::put(&format!("{name}/copy8")).header("x-amz-copy-source", &format!("/{source}")).header("x-amz-copy-source-if-match", "\"zzz\"").send(gw).await;
        assert_eq!(precondition.status, StatusCode::PRECONDITION_FAILED, "{}", precondition.shown());
        let modified = Req::put(&format!("{name}/copy9"))
            .header("x-amz-copy-source", &format!("/{source}"))
            .header("x-amz-copy-source-if-unmodified-since", "Wed, 21 Oct 2015 07:28:00 GMT")
            .send(gw)
            .await;
        assert_eq!(modified.status, StatusCode::PRECONDITION_FAILED, "{}", modified.shown());
        let other_bucket = Req::put("no-such-bucket-copy/x").header("x-amz-copy-source", &format!("/{source}")).send(gw).await;
        assert_eq!(other_bucket.error_code(), "NoSuchBucket", "{}", other_bucket.shown());
    });
}

#[test]
fn a_version_is_copied_by_its_id() {
    run(async {
        let gw = gateway().await;
        let name = gw.bucket_name("copyver");
        assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
        let on = Req::put(&name).query("versioning", "").body("<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>").send(gw).await;
        assert_eq!(on.status, StatusCode::OK);
        let source = format!("{name}/source");
        let first = Req::put(&source).body("first").send(gw).await;
        let v1 = first.header("x-amz-version-id").to_string();
        Req::put(&source).body("second").send(gw).await;
        let copied = Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{source}?versionId={v1}")).send(gw).await;
        assert_eq!(copied.status, StatusCode::OK, "{}", copied.shown());
        assert_eq!(copied.header("x-amz-copy-source-version-id"), v1);
        assert_eq!(Req::get(&format!("{name}/copy")).send(gw).await.body.as_ref(), b"first");
    });
}

#[test]
fn many_objects_are_deleted_in_one_request() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "multidel").await;
        for key in ["a", "b", "c"] {
            assert_eq!(Req::put(&format!("{name}/{key}")).body(key).send(gw).await.status, StatusCode::OK);
        }
        let document = "<Delete><Object><Key>a</Key></Object><Object><Key>b</Key></Object><Object><Key>absent</Key></Object><Object><Key>b</Key></Object></Delete>";
        let done = Req::post(&name).query("delete", "").body(document).with_md5().send(gw).await;
        assert_eq!(done.status, StatusCode::OK, "{}", done.shown());
        assert_eq!(done.text().matches("<Deleted>").count(), 4, "{}", done.shown());
        assert_eq!(Req::head(&format!("{name}/a")).send(gw).await.status, StatusCode::NOT_FOUND);
        assert_eq!(Req::head(&format!("{name}/c")).send(gw).await.status, StatusCode::OK);
        let quiet = Req::post(&name).query("delete", "").body("<Delete><Quiet>true</Quiet><Object><Key>c</Key></Object></Delete>").with_md5().send(gw).await;
        assert_eq!(quiet.text().matches("<Deleted>").count(), 0, "{}", quiet.shown());
        let bad_version = Req::post(&name).query("delete", "").body("<Delete><Object><Key>c</Key><VersionId>zzz</VersionId></Object></Delete>").with_md5().send(gw).await;
        assert!(bad_version.text().contains("<Error>"), "{}", bad_version.shown());
        let undigested = Req::post(&name).query("delete", "").body(document).send(gw).await;
        assert_eq!(undigested.error_code(), "MissingContentMD5", "{}", undigested.shown());
        let empty = Req::post(&name).query("delete", "").body("<Delete></Delete>").with_md5().send(gw).await;
        assert_eq!(empty.error_code(), "MalformedXML", "{}", empty.shown());
        let absent = Req::post("no-such-bucket-multidel").query("delete", "").body(document).with_md5().send(gw).await;
        assert_eq!(absent.error_code(), "NoSuchBucket", "{}", absent.shown());
    });
}

#[test]
fn restore_of_an_object_that_is_not_archived_is_refused() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "restore").await;
        let target = format!("{name}/obj");
        assert_eq!(Req::put(&target).body("x").send(gw).await.status, StatusCode::OK);
        let document = "<RestoreRequest><Days>1</Days></RestoreRequest>";
        let refused = Req::post(&target).query("restore", "").body(document).send(gw).await;
        assert!(refused.status.is_client_error(), "{}", refused.shown());
        let absent = Req::post(&format!("{name}/absent")).query("restore", "").body(document).send(gw).await;
        assert_eq!(absent.error_code(), "NoSuchKey", "{}", absent.shown());
    });
}

#[test]
fn select_runs_a_query_over_csv() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "select").await;
        let target = format!("{name}/data.csv");
        assert_eq!(Req::put(&target).body("id,name\n1,ann\n2,bob\n").send(gw).await.status, StatusCode::OK);
        let request = "<SelectObjectContentRequest><Expression>SELECT s.name FROM S3Object s WHERE s.id = '2'</Expression><ExpressionType>SQL</ExpressionType>\
                       <InputSerialization><CSV><FileHeaderInfo>USE</FileHeaderInfo></CSV></InputSerialization>\
                       <OutputSerialization><CSV></CSV></OutputSerialization></SelectObjectContentRequest>";
        let reply = Req::post(&target).query("select", "").query("select-type", "2").body(request).send(gw).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.shown());
        assert!(reply.text().contains("bob"), "{}", reply.shown());
        let broken = request.replace("SELECT s.name", "SELEKT s.name");
        let refused = Req::post(&target).query("select", "").query("select-type", "2").body(broken).send(gw).await;
        assert!(refused.status.is_client_error(), "{}", refused.shown());
    });
}
