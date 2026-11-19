//! PutObject, GetObject, HeadObject and DeleteObject: the data path, the headers, the conditions and the refusals.
use super::{gateway, run, Gateway, Req};
use http::StatusCode;

async fn bucket(gw: &Gateway, stem: &str) -> String {
    let name = gw.bucket_name(stem);
    assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
    name
}

async fn versioned(gw: &Gateway, stem: &str) -> String {
    let name = bucket(gw, stem).await;
    let on = Req::put(&name).query("versioning", "").body("<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>").send(gw).await;
    assert_eq!(on.status, StatusCode::OK, "{}", on.shown());
    name
}

#[test]
fn an_object_is_written_read_and_deleted() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "objects").await;
        let put = Req::put(&format!("{name}/dir/hello.txt")).body("hello world").send(gw).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        assert_eq!(put.header("etag"), "\"5eb63bbbe01eeed093cb22bb8f5acdc3\"");
        let got = Req::get(&format!("{name}/dir/hello.txt")).send(gw).await;
        assert_eq!(got.status, StatusCode::OK, "{}", got.shown());
        assert_eq!(got.body.as_ref(), b"hello world");
        assert_eq!(got.header("content-length"), "11");
        let head = Req::head(&format!("{name}/dir/hello.txt")).send(gw).await;
        assert_eq!(head.status, StatusCode::OK);
        assert_eq!(head.header("content-length"), "11");
        let deleted = Req::delete(&format!("{name}/dir/hello.txt")).send(gw).await;
        assert_eq!(deleted.status, StatusCode::NO_CONTENT);
        assert_eq!(Req::get(&format!("{name}/dir/hello.txt")).send(gw).await.error_code(), "NoSuchKey");
        assert_eq!(Req::head(&format!("{name}/dir/hello.txt")).send(gw).await.status, StatusCode::NOT_FOUND);
        let again = Req::delete(&format!("{name}/dir/hello.txt")).send(gw).await;
        assert_eq!(again.status, StatusCode::NO_CONTENT);
    });
}

#[test]
fn metadata_and_headers_come_back_with_the_object() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "meta").await;
        let target = format!("{name}/doc.json");
        let put = Req::put(&target)
            .header("Content-Type", "application/json")
            .header("Cache-Control", "max-age=60")
            .header("Content-Disposition", "attachment; filename=doc.json")
            .header("Content-Encoding", "identity")
            .header("Content-Language", "en")
            .header("Expires", "Wed, 21 Oct 2037 07:28:00 GMT")
            .header("x-amz-meta-owner", "alice")
            .header("x-amz-tagging", "k1=v1&k2=v2")
            .body("{}")
            .send(gw)
            .await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        let head = Req::head(&target).send(gw).await;
        assert_eq!(head.header("content-type"), "application/json");
        assert_eq!(head.header("cache-control"), "max-age=60");
        assert_eq!(head.header("x-amz-meta-owner"), "alice");
        assert_eq!(head.header("x-amz-tagging-count"), "2");
        assert!(head.header("last-modified").ends_with("GMT"));
        let overridden = Req::get(&target).query("response-content-type", "text/plain").query("response-cache-control", "no-store").send(gw).await;
        assert_eq!(overridden.header("content-type"), "text/plain");
        assert_eq!(overridden.header("cache-control"), "no-store");
        let bad_tags = Req::put(&format!("{name}/t")).header("x-amz-tagging", "k=v&k=w").body("x").send(gw).await;
        assert!(bad_tags.status.is_client_error(), "{}", bad_tags.shown());
    });
}

#[test]
fn ranges_and_part_numbers_answer_partial_content() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "range").await;
        let target = format!("{name}/digits");
        assert_eq!(Req::put(&target).body("0123456789").send(gw).await.status, StatusCode::OK);
        let middle = Req::get(&target).header("Range", "bytes=2-5").send(gw).await;
        assert_eq!(middle.status, StatusCode::PARTIAL_CONTENT);
        assert_eq!(middle.body.as_ref(), b"2345");
        assert_eq!(middle.header("content-range"), "bytes 2-5/10");
        let tail = Req::get(&target).header("Range", "bytes=-3").send(gw).await;
        assert_eq!(tail.body.as_ref(), b"789");
        let open = Req::get(&target).header("Range", "bytes=8-").send(gw).await;
        assert_eq!(open.body.as_ref(), b"89");
        let beyond = Req::get(&target).header("Range", "bytes=50-60").send(gw).await;
        assert_eq!(beyond.error_code(), "InvalidRange", "{}", beyond.shown());
        let head = Req::head(&target).header("Range", "bytes=0-1").send(gw).await;
        assert_eq!(head.status, StatusCode::PARTIAL_CONTENT);
        let part = Req::get(&target).query("partNumber", "1").send(gw).await;
        assert_eq!(part.status, StatusCode::PARTIAL_CONTENT, "{}", part.shown());
        assert_eq!(part.body.as_ref(), b"0123456789");
        let missing_part = Req::get(&target).query("partNumber", "4").send(gw).await;
        assert_eq!(missing_part.error_code(), "InvalidPartNumber", "{}", missing_part.shown());
        let both = Req::get(&target).query("partNumber", "1").header("Range", "bytes=0-1").send(gw).await;
        assert_eq!(both.status, StatusCode::BAD_REQUEST, "{}", both.shown());
    });
}

#[test]
fn conditional_reads_follow_the_validators() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "cond").await;
        let target = format!("{name}/obj");
        let put = Req::put(&target).body("conditional").send(gw).await;
        let etag = put.header("etag").to_string();
        let same = Req::get(&target).header("If-None-Match", &etag).send(gw).await;
        assert_eq!(same.status, StatusCode::NOT_MODIFIED);
        let other = Req::get(&target).header("If-None-Match", "\"zzz\"").send(gw).await;
        assert_eq!(other.status, StatusCode::OK);
        let matching = Req::get(&target).header("If-Match", &etag).send(gw).await;
        assert_eq!(matching.status, StatusCode::OK);
        let mismatch = Req::get(&target).header("If-Match", "\"zzz\"").send(gw).await;
        assert_eq!(mismatch.status, StatusCode::PRECONDITION_FAILED);
        let future = "Wed, 21 Oct 2037 07:28:00 GMT";
        let unmodified = Req::get(&target).header("If-Modified-Since", future).send(gw).await;
        assert_eq!(unmodified.status, StatusCode::NOT_MODIFIED);
        let past = "Wed, 21 Oct 2015 07:28:00 GMT";
        let modified = Req::get(&target).header("If-Unmodified-Since", past).send(gw).await;
        assert_eq!(modified.status, StatusCode::PRECONDITION_FAILED);
        let head = Req::head(&target).header("If-None-Match", &etag).send(gw).await;
        assert_eq!(head.status, StatusCode::NOT_MODIFIED);
        let head = Req::head(&target).header("If-Match", "\"zzz\"").send(gw).await;
        assert_eq!(head.status, StatusCode::PRECONDITION_FAILED);
    });
}

#[test]
fn a_write_is_refused_when_what_the_client_declared_is_wrong() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "refuse").await;
        let target = format!("{name}/obj");
        let wrong_md5 = Req::put(&target).header("Content-MD5", "AAAAAAAAAAAAAAAAAAAAAA==").body("data").send(gw).await;
        assert_eq!(wrong_md5.error_code(), "BadDigest", "{}", wrong_md5.shown());
        let bad_md5 = Req::put(&target).header("Content-MD5", "!!!").body("data").send(gw).await;
        assert_eq!(bad_md5.error_code(), "InvalidDigest", "{}", bad_md5.shown());
        let right_md5 = Req::put(&target).body("data").with_md5().send(gw).await;
        assert_eq!(right_md5.status, StatusCode::OK, "{}", right_md5.shown());
        let copy = Req::put(&target).header("x-amz-copy-source", "/a/b").body("data").send(gw).await;
        assert_eq!(copy.error_code(), "InvalidArgument");
        let class = Req::put(&target).header("x-amz-storage-class", "COLD").body("data").send(gw).await;
        assert_eq!(class.error_code(), "InvalidStorageClass");
        let append = Req::put(&target).header("x-amz-write-offset-bytes", "4").body("data").send(gw).await;
        assert_eq!(append.error_code(), "NotImplemented", "{}", append.shown());
        let hash = Req::put(&target).header("x-amz-content-sha256", &"0".repeat(64)).body("data").send(gw).await;
        assert!(!hash.status.is_success(), "{}", hash.shown());
        let unsigned = Req::put(&target).header("x-amz-content-sha256", "UNSIGNED-PAYLOAD").body("unsigned").send(gw).await;
        assert_eq!(unsigned.status, StatusCode::OK, "{}", unsigned.shown());
        let checksum = Req::put(&target).header("x-amz-checksum-crc32", "AAAAAA==").body("data").send(gw).await;
        assert!(checksum.status.is_client_error(), "{}", checksum.shown());
        let absent = Req::put("no-such-bucket-refuse/obj").body("data").send(gw).await;
        assert_eq!(absent.error_code(), "NoSuchBucket");
        let long_key = "k".repeat(1100);
        let too_long = Req::put(&format!("{name}/{long_key}")).body("data").send(gw).await;
        assert_eq!(too_long.error_code(), "KeyTooLongError", "{}", too_long.shown());
    });
}

#[test]
fn a_checksum_the_client_sends_is_verified_and_answered() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "crc").await;
        let target = format!("{name}/obj");
        // crc32 of "hello world" is 0x0d4a1185
        let put = Req::put(&target).header("x-amz-checksum-crc32", "DUoRhQ==").body("hello world").send(gw).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        assert_eq!(put.header("x-amz-checksum-crc32"), "DUoRhQ==");
        let head = Req::head(&target).header("x-amz-checksum-mode", "ENABLED").send(gw).await;
        assert_eq!(head.header("x-amz-checksum-crc32"), "DUoRhQ==");
        let wrong = Req::put(&target).header("x-amz-checksum-crc32", "AAAAAA==").body("hello world").send(gw).await;
        assert_eq!(wrong.error_code(), "XAmzContentChecksumMismatch", "{}", wrong.shown());
    });
}

#[test]
fn a_larger_object_survives_the_erasure_coding() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "big").await;
        let target = format!("{name}/big.bin");
        let data: Vec<u8> = (0..3_000_000u32).map(|n| (n % 251) as u8).collect();
        let put = Req::put(&target).body(data.clone()).send(gw).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        let got = Req::get(&target).send(gw).await;
        assert_eq!(got.body.as_ref(), data.as_slice());
        let slice = Req::get(&target).header("Range", "bytes=1048570-1048590").send(gw).await;
        assert_eq!(slice.body.as_ref(), &data[1_048_570..=1_048_590]);
    });
}

#[test]
fn versions_delete_markers_and_specific_versions() {
    run(async {
        let gw = gateway().await;
        let name = versioned(gw, "vers").await;
        let target = format!("{name}/obj");
        let first = Req::put(&target).body("one").send(gw).await;
        let second = Req::put(&target).body("two").send(gw).await;
        let (v1, v2) = (first.header("x-amz-version-id").to_string(), second.header("x-amz-version-id").to_string());
        assert!(!v1.is_empty() && v1 != v2);
        let latest = Req::get(&target).send(gw).await;
        assert_eq!(latest.body.as_ref(), b"two");
        assert_eq!(latest.header("x-amz-version-id"), v2);
        let old = Req::get(&target).query("versionId", &v1).send(gw).await;
        assert_eq!(old.body.as_ref(), b"one");
        let marker = Req::delete(&target).send(gw).await;
        assert_eq!(marker.status, StatusCode::NO_CONTENT);
        assert_eq!(marker.header("x-amz-delete-marker"), "true");
        let marker_id = marker.header("x-amz-version-id").to_string();
        let hidden = Req::get(&target).send(gw).await;
        assert_eq!(hidden.status, StatusCode::NOT_FOUND);
        assert_eq!(hidden.header("x-amz-delete-marker"), "true");
        assert_eq!(Req::head(&target).send(gw).await.status, StatusCode::NOT_FOUND);
        let on_marker = Req::get(&target).query("versionId", &marker_id).send(gw).await;
        assert_eq!(on_marker.status, StatusCode::METHOD_NOT_ALLOWED, "{}", on_marker.shown());
        let purged = Req::delete(&target).query("versionId", &v2).send(gw).await;
        assert_eq!(purged.status, StatusCode::NO_CONTENT);
        assert_eq!(purged.header("x-amz-version-id"), v2);
        let unmarked = Req::delete(&target).query("versionId", &marker_id).send(gw).await;
        assert_eq!(unmarked.status, StatusCode::NO_CONTENT);
        assert_eq!(Req::get(&target).send(gw).await.body.as_ref(), b"one");
        let unknown = Req::get(&target).query("versionId", "00000000-0000-0000-0000-000000000000").send(gw).await;
        assert_eq!(unknown.error_code(), "NoSuchVersion", "{}", unknown.shown());
        let malformed = Req::get(&target).query("versionId", "not-a-version").send(gw).await;
        assert_eq!(malformed.error_code(), "InvalidArgument", "{}", malformed.shown());
    });
}

#[test]
fn a_conditional_delete_needs_the_matching_etag() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "ifmatch").await;
        let target = format!("{name}/obj");
        let put = Req::put(&target).body("x").send(gw).await;
        let etag = put.header("etag").to_string();
        assert_eq!(Req::delete(&target).header("If-Match", "\"other\"").send(gw).await.status, StatusCode::PRECONDITION_FAILED);
        assert_eq!(Req::head(&target).send(gw).await.status, StatusCode::OK);
        assert_eq!(Req::delete(&target).header("If-Match", &etag).send(gw).await.status, StatusCode::NO_CONTENT);
        let missing = Req::delete(&target).header("If-Match", &etag).send(gw).await;
        assert!(missing.status.is_client_error(), "{}", missing.shown());
    });
}

#[test]
fn a_write_with_if_none_match_does_not_replace() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "ifnone").await;
        let target = format!("{name}/obj");
        let first = Req::put(&target).header("If-None-Match", "*").body("one").send(gw).await;
        assert_eq!(first.status, StatusCode::OK, "{}", first.shown());
        let second = Req::put(&target).header("If-None-Match", "*").body("two").send(gw).await;
        assert_eq!(second.status, StatusCode::PRECONDITION_FAILED, "{}", second.shown());
        assert_eq!(Req::get(&target).send(gw).await.body.as_ref(), b"one");
        let etag = Req::head(&target).send(gw).await.header("etag").to_string();
        let guarded = Req::put(&target).header("If-Match", &etag).body("three").send(gw).await;
        assert_eq!(guarded.status, StatusCode::OK, "{}", guarded.shown());
        let stale = Req::put(&target).header("If-Match", &etag).body("four").send(gw).await;
        assert_eq!(stale.status, StatusCode::PRECONDITION_FAILED, "{}", stale.shown());
    });
}

#[test]
fn keys_with_special_characters_roundtrip() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "keys").await;
        for key in ["a b", "ünï/cødé", "plus+sign", "percent%20", "trailing/", "dot.dot", "eq=amp&q?"] {
            let put = Req::put(&format!("{name}/{key}")).body(key.as_bytes().to_vec()).send(gw).await;
            assert_eq!(put.status, StatusCode::OK, "{key}: {}", put.text());
            let got = Req::get(&format!("{name}/{key}")).send(gw).await;
            assert_eq!(got.body.as_ref(), key.as_bytes(), "{key}");
        }
        let traversal = Req::get(&format!("{name}/a/../b")).send(gw).await;
        assert_eq!(traversal.status, StatusCode::BAD_REQUEST);
    });
}

#[test]
fn another_user_without_a_policy_is_denied_and_anonymous_follows_the_bucket_policy() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "anon").await;
        let target = format!("{name}/obj");
        assert_eq!(Req::put(&target).body("secret").send(gw).await.status, StatusCode::OK);
        let denied = Req::get(&target).anonymous().send(gw).await;
        assert_eq!(denied.status, StatusCode::FORBIDDEN, "{}", denied.shown());
        let policy = format!(
            r#"{{"Version":"2012-10-17","Statement":[{{"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::{name}/*"]}}]}}"#
        );
        assert_eq!(Req::put(&name).query("policy", "").body(policy).send(gw).await.status, StatusCode::NO_CONTENT);
        let allowed = Req::get(&target).anonymous().send(gw).await;
        assert_eq!(allowed.body.as_ref(), b"secret", "{}", allowed.shown());
        let still_denied = Req::put(&target).anonymous().body("overwrite").send(gw).await;
        assert_eq!(still_denied.status, StatusCode::FORBIDDEN, "{}", still_denied.shown());
        let wrong_secret = Req::get(&target).user(super::gateway::ROOT_ACCESS, "wrong-secret-key").send(gw).await;
        assert_eq!(wrong_secret.error_code(), "SignatureDoesNotMatch", "{}", wrong_secret.shown());
        let unknown = Req::get(&target).user("nobody-at-all", "whatever-secret-key").send(gw).await;
        assert_eq!(unknown.error_code(), "InvalidAccessKeyId", "{}", unknown.shown());
    });
}
