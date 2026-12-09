use super::*;

/// The requests that name a version, with a name that is no version.
pub(crate) fn version_variants() -> Vec<Case> {
    let tags = "<Tagging><TagSet><Tag><Key>k</Key><Value>v</Value></Tag></TagSet></Tagging>";
    let retention = "<Retention><Mode>GOVERNANCE</Mode><RetainUntilDate>2037-01-01T00:00:00.000Z</RetainUntilDate></Retention>";
    let hold = "<LegalHold><Status>ON</Status></LegalHold>";
    let on = |request: Req| request.query("versionId", "not-an-id");
    vec![
        case("get tags of a version that is no version", sources_in(Start::Locked), move |name| on(Req::get(&format!("{name}/obj")).query("tagging", ""))),
        case("put tags of a version that is no version", sources_in(Start::Locked), move |name| on(Req::put(&format!("{name}/obj")).query("tagging", "").body(tags))),
        case("delete tags of a version that is no version", sources_in(Start::Locked), move |name| on(Req::delete(&format!("{name}/obj")).query("tagging", ""))),
        case("get a retention of a version that is no version", sources_in(Start::Locked), move |name| on(Req::get(&format!("{name}/obj")).query("retention", ""))),
        case("put a retention of a version that is no version", sources_in(Start::Locked), move |name| on(Req::put(&format!("{name}/obj")).query("retention", "").body(retention).with_md5())),
        case("get a hold of a version that is no version", sources_in(Start::Locked), move |name| on(Req::get(&format!("{name}/obj")).query("legal-hold", ""))),
        case("put a hold of a version that is no version", sources_in(Start::Locked), move |name| on(Req::put(&format!("{name}/obj")).query("legal-hold", "").body(hold).with_md5())),
        case("get attributes of a version that is no version", sources(), move |name| on(Req::get(&format!("{name}/plain.txt")).query("attributes", "").header("x-amz-object-attributes", "ETag"))),
        case("get a version that is no version", sources(), move |name| on(Req::get(&format!("{name}/plain.txt")))),
        case("head a version that is no version", sources(), move |name| on(Req::head(&format!("{name}/plain.txt")))),
        case("select over a version that is no version", sources(), move |name| on(Req::post(&format!("{name}/plain.txt")).query("select", "").query("select-type", "2").body(SELECT_ALL))),
        case("restore a version that is no version", sources(), move |name| on(Req::post(&format!("{name}/plain.txt")).query("restore", "").body("<RestoreRequest><Days>1</Days></RestoreRequest>"))),
        case("get the acl of a version that is no version", sources(), move |name| on(Req::get(&format!("{name}/plain.txt")).query("acl", ""))),
        case("put the acl of an object", sources(), |name| Req::put(&format!("{name}/plain.txt")).query("acl", "").header("x-amz-acl", "private")),
        case("put the acl of an object with a canned acl that is not valid", sources(), |name| Req::put(&format!("{name}/plain.txt")).query("acl", "").header("x-amz-acl", "whatever")),
        case("put the acl of a bucket", sources(), |name| Req::put(name).query("acl", "").header("x-amz-acl", "private")),
        case("put the acl of a bucket with a canned acl that is not valid", sources(), |name| Req::put(name).query("acl", "").header("x-amz-acl", "whatever")),
        case("put the acl of a bucket with a document", sources(), |name| Req::put(name).query("acl", "").body("<AccessControlPolicy><Owner><ID>x</ID></Owner><AccessControlList></AccessControlList></AccessControlPolicy>")),
        case("copy from a version that is no version", sources(), |name| Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/plain.txt?versionId=not-an-id"))),
        case("delete an object with a version that is no version", sources(), move |name| on(Req::delete(&format!("{name}/plain.txt")))),
        case("put an object with a version that is no version", sources(), move |name| on(Req::put(&format!("{name}/plain.txt")).body("x"))),
    ]
}

#[test]
fn the_names_of_versions_that_are_no_versions_survive_every_method_of_the_object_layer_failing() {
    run(async {
        let site = site().await;
        site.all_methods(version_variants(), &[0]).await;
        site.all_calls(version_variants()).await;
    });
}

#[test]
fn the_lists_of_encrypted_objects_say_so_when_the_key_service_is_gone() {
    run(async {
        let site = site().await;
        let gw = site.gateway;
        let name = gw.bucket_name("kms-gone");
        prepare(gw, &name, Start::Versioned).await;
        for (key, headers) in [("managed", SSE_S3), ("service", KMS)] {
            let put = with_headers(Req::put(&format!("{name}/{key}")), headers).body("some data").send(gw).await;
            assert!(put.status.is_success(), "{}", put.shown());
        }
        let upload = with_headers(Req::post(&format!("{name}/big")).query("uploads", ""), SSE_S3).send(gw).await;
        let id = upload.element("UploadId").unwrap_or_default();
        let part = with_headers(Req::put(&format!("{name}/big")).query("partNumber", "1").query("uploadId", &id), SSE_S3).body("some data").send(gw).await;
        assert!(part.status.is_success(), "{}", part.shown());
        let before = Req::get(&name).send(gw).await;
        assert!(before.status.is_success(), "{}", before.shown());
        // the key service is not there any more
        gw.state.cells.cfg.kms.svc_set(None);
        let complete = "<CompleteMultipartUpload><Part><PartNumber>1</PartNumber><ETag>x</ETag></Part></CompleteMultipartUpload>";
        for request in [
            Req::get(&name),
            Req::get(&name).query("list-type", "2"),
            Req::get(&name).query("versions", ""),
            Req::get(&name).query("uploads", ""),
            Req::get(&format!("{name}/big")).query("uploadId", &id),
            Req::get(&format!("{name}/managed")),
            Req::get(&format!("{name}/service")).query("attributes", "").header("x-amz-object-attributes", "ETag,Checksum"),
            Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/managed")),
            Req::post(&format!("{name}/big")).query("uploadId", &id).body(complete),
        ] {
            let reply = request.send(gw).await;
            assert!(reply.status.as_u16() > 0, "{}", reply.shown());
        }
    });
}

pub(crate) fn creation_variants() -> Vec<Case> {
    let create = |headers: Headers| move |name: &str| with_headers(Req::post(&format!("{name}/big")).query("uploads", ""), headers);
    let range = |first: &'static str| move |name: &str| Req::post(&format!("{name}/big")).query("uploadId", &upload_of(name)).body(first.to_string());
    vec![
        case("create an upload with a customer key and a managed key", started(Start::Bucket), |name| with_headers(Req::post(&format!("{name}/big")).query("uploads", "").header("x-amz-server-side-encryption", "AES256"), SSEC)),
        case("create an upload with a customer key", started(Start::Bucket), create(SSEC)),
        case("create an upload with a customer key and a compressible name", started(Start::Bucket), |name| with_headers(Req::post(&format!("{name}/big.txt")).query("uploads", ""), SSEC)),
        case("create an upload with a managed key", started(Start::Bucket), create(SSE_S3)),
        case("create an upload of a compressible name", started(Start::Bucket), |name| Req::post(&format!("{name}/big.txt")).query("uploads", "").header("content-type", "text/plain")),
        case("create an upload with a checksum algorithm that is not known", started(Start::Bucket), create(&[("x-amz-checksum-algorithm", "ROT13")])),
        case("create an upload with a checksum type and no algorithm", started(Start::Bucket), create(&[("x-amz-checksum-type", "COMPOSITE")])),
        case("create an upload with a checksum type that does not go with the algorithm", started(Start::Bucket), create(&[("x-amz-checksum-algorithm", "CRC64NVME"), ("x-amz-checksum-type", "COMPOSITE")])),
        case("create an upload with a type of checksum that is not known", started(Start::Bucket), create(&[("x-amz-checksum-algorithm", "SHA1"), ("x-amz-checksum-type", "SIDEWAYS")])),
        case("create an upload with a checksum algorithm", started(Start::Bucket), create(&[("x-amz-checksum-algorithm", "SHA1")])),
        case("create an upload with a name that is a directory", started(Start::Bucket), |name| Req::post(&format!("{name}/dir/")).query("uploads", "")),
        case("create an upload with metadata that is too large", started(Start::Bucket), |name| Req::post(&format!("{name}/big")).query("uploads", "").header("x-amz-meta-large", &"v".repeat(2200))),
        case("create an upload with a class that is not valid", started(Start::Bucket), create(&[("x-amz-storage-class", "COLD")])),
        case("create an upload with tags that are not valid", started(Start::Bucket), create(&[("x-amz-tagging", "a=b&a=c")])),
        case("create an upload under a lock", started(Start::Locked), create(&[("x-amz-object-lock-mode", "COMPLIANCE"), ("x-amz-object-lock-retain-until-date", "2037-01-01T00:00:00.000Z"), ("x-amz-object-lock-legal-hold", "ON")])),
        case("create an upload with a lock that is wrong", started(Start::Locked), create(&[("x-amz-object-lock-mode", "COMPLIANCE")])),
        case("create an upload with a lock in a bucket without one", started(Start::Bucket), create(&[("x-amz-object-lock-legal-hold", "ON")])),
        case("create an upload with a tagging timestamp", started(Start::Locked), create(&[("X-S3lite-Source-Replication-Request", "true"), ("X-Amz-Bucket-Replication-Status", "REPLICA"), ("X-S3lite-Source-Replication-Tagging-Timestamp", "2031-01-02T03:04:05.000000006Z"), ("x-amz-tagging", "a=b")])),
        case("create an upload over an object that is there", sources(), |name| Req::post(&format!("{name}/plain.txt")).query("uploads", "")),
        case("create an upload with a condition", sources(), create(&[("if-none-match", "*")])),
        case("complete an upload without parts", upload_with("big", NONE, None), range("<CompleteMultipartUpload></CompleteMultipartUpload>")),
        case("complete an upload with a part that is not there", upload_with("big", NONE, Some(NONE)), range("<CompleteMultipartUpload><Part><PartNumber>7</PartNumber><ETag>x</ETag></Part></CompleteMultipartUpload>")),
        case("complete an upload with parts out of order", upload_with("big", NONE, Some(NONE)), range("<CompleteMultipartUpload><Part><PartNumber>2</PartNumber><ETag>x</ETag></Part><Part><PartNumber>1</PartNumber><ETag>y</ETag></Part></CompleteMultipartUpload>")),
        case("complete an upload with a document that is not valid", upload_with("big", NONE, Some(NONE)), range("<CompleteMultipartUpload>")),
        case("complete an upload with a condition", upload_with("big", NONE, Some(NONE)), |name| Req::post(&format!("{name}/big")).query("uploadId", &upload_of(name)).header("if-none-match", "*").body(complete_of(name))),
        case("complete an upload under a lock", upload_with("big", &[("x-amz-object-lock-mode", "GOVERNANCE"), ("x-amz-object-lock-retain-until-date", "2037-01-01T00:00:00.000Z")], Some(NONE)), |name| {
            Req::post(&format!("{name}/big")).query("uploadId", &upload_of(name)).header("x-amz-bypass-governance-retention", "true").body(complete_of(name))
        }),
    ]
}

#[test]
fn the_creations_of_uploads_survive_every_method_of_the_object_layer_failing() {
    run(async {
        let site = site().await;
        site.all_methods(creation_variants(), &[0]).await;
        site.all_calls(creation_variants()).await;
    });
}

#[test]
fn the_creations_of_uploads_survive_a_failing_call_when_objects_are_compressed() {
    run(async {
        site_with(Setup { compression: true, ..Setup::full() }).await.all_calls(creation_variants()).await;
    });
}

/// Sub-resources of a bucket that the server does not serve, hosts and paths of an odd kind.
pub(crate) fn odd_variants() -> Vec<Case> {
    let mut cases = Vec::new();
    for (method, query, value) in [
        ("GET", "analytics", "id1"),
        ("PUT", "analytics", "id1"),
        ("DELETE", "analytics", "id1"),
        ("GET", "metrics", "id1"),
        ("PUT", "metrics", "id1"),
        ("GET", "inventory", "id1"),
        ("DELETE", "inventory", "id1"),
        ("GET", "intelligent-tiering", "id1"),
        ("GET", "ownershipControls", ""),
        ("PUT", "ownershipControls", ""),
        ("GET", "publicAccessBlock", ""),
        ("DELETE", "publicAccessBlock", ""),
        ("PUT", "accelerate", ""),
        ("PUT", "requestPayment", ""),
        ("PUT", "logging", ""),
        ("PUT", "website", ""),
        ("DELETE", "website", ""),
        ("GET", "abac", ""),
        ("GET", "session", ""),
    ] {
        cases.push(case("a sub-resource of a bucket", started(Start::Bucket), move |name| {
            let request = match method {
                "GET" => Req::get(name),
                "PUT" => Req::put(name).body("<Configuration/>"),
                _ => Req::delete(name),
            };
            request.query(query, value)
        }));
    }
    for (query, value) in [("torrent", ""), ("acl", ""), ("tagging", ""), ("legal-hold", ""), ("retention", ""), ("analytics", ""), ("select", "")] {
        cases.push(case("a sub-resource of an object", sources(), move |name| Req::get(&format!("{name}/plain.txt")).query(query, value)));
    }
    cases.extend([
        case("a host with a port", started(Start::Bucket), |name| Req::get(name).host("localhost:80")),
        case("a host of a bracket", started(Start::Bucket), |name| Req::get(name).host("[::1]:443")),
        case("a host that is not valid", started(Start::Bucket), |name| Req::get(name).host("a b")),
        case("a host that is empty", started(Start::Bucket), |name| Req::get(name).host("")),
        case("a path of dots", sources(), |name| Req::get(&format!("{name}/a/./b/../c"))),
        case("a path of slashes", sources(), |name| Req::get(&format!("{name}//plain.txt"))),
        case("a path of an encoded dot", sources(), |name| Req::get(&format!("{name}/%2e%2e/x"))),
        case("a path of a name that is very long", sources(), |name| Req::get(&format!("{name}/{}", "n".repeat(1500)))),
        case("a path of a unicode name", sources(), |name| Req::put(&format!("{name}/\u{e9}t\u{e9}/\u{4e2d}\u{6587}.txt")).body("x")),
        case("a bucket name that is not valid", started(Start::Nothing), |_| Req::put("Bad_Bucket_Name")),
        case("a bucket name that is too short", started(Start::Nothing), |_| Req::put("ab")),
        case("a bucket name of an address", started(Start::Nothing), |_| Req::put("192.168.1.1")),
        case("an options request", started(Start::Bucket), |name| Req::options(name)),
        case("a request that is not signed", sources(), |name| Req::get(&format!("{name}/plain.txt")).anonymous()),
        case("a request that is signed in the query", sources(), |name| Req::get(&format!("{name}/plain.txt")).signing(crate::tests::request::Signing::Presigned { expires: 60 })),
        case("a request that is signed in the old way", sources(), |name| Req::get(&format!("{name}/plain.txt")).signing(crate::tests::request::Signing::V2)),
        case("a request that is signed late", sources(), |name| Req::get(&format!("{name}/plain.txt")).skewed(4000)),
        case("a request that is signed in another region", sources(), |name| Req::get(&format!("{name}/plain.txt")).region("eu-west-1")),
    ]);
    cases
}

#[test]
fn odd_requests_survive_every_method_of_the_object_layer_failing() {
    run(async {
        let site = site().await;
        site.all_methods(odd_variants(), &[0]).await;
        site.all_calls(odd_variants()).await;
    });
}
