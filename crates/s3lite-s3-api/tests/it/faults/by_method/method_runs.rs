use super::*;

pub(crate) fn object_cases() -> Vec<Case> {
    let versioned = || started(Start::Versioned);
    let locked = || started(Start::Locked);
    vec![
        case("put", started(Start::Bucket), |name| Req::put(&format!("{name}/new")).body("some data")),
        case("put over an object", versioned(), |name| Req::put(&format!("{name}/obj")).body("again")),
        case("put with metadata and tags", versioned(), |name| {
            Req::put(&format!("{name}/new")).header("x-amz-meta-owner", "alice").header("x-amz-tagging", "a=b").header("content-type", "text/plain").body("some data")
        }),
        case("put under a lock", locked(), |name| {
            Req::put(&format!("{name}/new")).header("x-amz-object-lock-mode", "GOVERNANCE").header("x-amz-object-lock-retain-until-date", "2037-01-01T00:00:00.000Z").header("x-amz-object-lock-legal-hold", "ON").body("held")
        }),
        case("put with a customer key", versioned(), |name| {
            Req::put(&format!("{name}/new"))
                .header("x-amz-server-side-encryption-customer-algorithm", "AES256")
                .header("x-amz-server-side-encryption-customer-key", SSEC_KEY)
                .header("x-amz-server-side-encryption-customer-key-MD5", SSEC_MD5)
                .body("secret")
        }),
        case("put with a managed key", versioned(), |name| Req::put(&format!("{name}/new")).header("x-amz-server-side-encryption", "AES256").body("secret")),
        case("put with a kms key", versioned(), |name| {
            Req::put(&format!("{name}/new")).header("x-amz-server-side-encryption", "aws:kms").header("x-amz-server-side-encryption-aws-kms-key-id", "gateway-key").body("secret")
        }),
        case("put of a compressible object", versioned(), |name| Req::put(&format!("{name}/new.txt")).header("content-type", "text/plain").body("a".repeat(5000))),
        case("put with a condition", versioned(), |name| Req::put(&format!("{name}/obj")).header("if-none-match", "*").body("again")),
        case("get", versioned(), |name| Req::get(&format!("{name}/obj"))),
        case("get a version", versioned(), |name| Req::get(&format!("{name}/obj")).query("versionId", "null")),
        case("get a range", versioned(), |name| Req::get(&format!("{name}/obj")).header("range", "bytes=2-5")),
        case("get a part", versioned(), |name| Req::get(&format!("{name}/obj")).query("partNumber", "1")),
        case("get with overrides", versioned(), |name| Req::get(&format!("{name}/obj")).query("response-content-type", "text/csv").header("x-amz-checksum-mode", "ENABLED")),
        case("get with conditions", versioned(), |name| Req::get(&format!("{name}/obj")).header("if-none-match", "\"nope\"").header("if-modified-since", "Wed, 21 Oct 2015 07:28:00 GMT")),
        case("get with a wrong condition", versioned(), |name| Req::get(&format!("{name}/obj")).header("if-match", "\"nope\"")),
        case("head", versioned(), |name| Req::head(&format!("{name}/obj"))),
        case("head a version", versioned(), |name| Req::head(&format!("{name}/obj")).query("versionId", "null")),
        case("head a part", versioned(), |name| Req::head(&format!("{name}/obj")).query("partNumber", "1")),
        case("get an absent object", versioned(), |name| Req::get(&format!("{name}/absent"))),
        case("delete", versioned(), |name| Req::delete(&format!("{name}/obj"))),
        case("delete a version", versioned(), |name| Req::delete(&format!("{name}/obj")).query("versionId", "null")),
        case("delete under governance", locked(), |name| Req::delete(&format!("{name}/obj")).header("x-amz-bypass-governance-retention", "true")),
        case("delete with a condition", versioned(), |name| Req::delete(&format!("{name}/obj")).header("if-match", "*")),
        case("delete many", versioned(), |name| Req::post(name).query("delete", "").body(DELETE_MANY).with_md5()),
        case("delete many versions", versioned(), |name| Req::post(name).query("delete", "").body(DELETE_VERSIONS).with_md5()),
        case("delete many under a lock", locked(), |name| Req::post(name).query("delete", "").body(DELETE_MANY).with_md5()),
        case("delete many quietly", versioned(), |name| {
            Req::post(name).query("delete", "").body("<Delete><Quiet>true</Quiet><Object><Key>obj</Key></Object></Delete>").with_md5()
        }),
        case("put tagging", versioned(), |name| Req::put(&format!("{name}/obj")).query("tagging", "").body(TAGS)),
        case("get tagging", after(Start::Versioned, vec![Box::new(|name| Req::put(&format!("{name}/obj")).query("tagging", "").body(TAGS))]), |name| Req::get(&format!("{name}/obj")).query("tagging", "")),
        case("delete tagging", after(Start::Versioned, vec![Box::new(|name| Req::put(&format!("{name}/obj")).query("tagging", "").body(TAGS))]), |name| Req::delete(&format!("{name}/obj")).query("tagging", "")),
        case("get acl", versioned(), |name| Req::get(&format!("{name}/obj")).query("acl", "")),
        case("attributes", versioned(), |name| {
            Req::get(&format!("{name}/obj")).query("attributes", "").header("x-amz-object-attributes", "ETag,ObjectSize,StorageClass,Checksum,ObjectParts")
        }),
        case("put retention", locked(), |name| Req::put(&format!("{name}/obj")).query("retention", "").body(RETENTION).with_md5()),
        case("get retention", locked(), |name| Req::get(&format!("{name}/obj")).query("retention", "")),
        case("put legal hold", locked(), |name| Req::put(&format!("{name}/obj")).query("legal-hold", "").body(HOLD).with_md5()),
        case("get legal hold", locked(), |name| Req::get(&format!("{name}/obj")).query("legal-hold", "")),
        case("restore", versioned(), |name| Req::post(&format!("{name}/obj")).query("restore", "").body(RESTORE)),
        case("select", after(Start::Bucket, vec![Box::new(|name| Req::put(&format!("{name}/data.csv")).body("a,b\n1,2\n3,4\n"))]), |name| {
            Req::post(&format!("{name}/data.csv")).query("select", "").query("select-type", "2").body(SELECT)
        }),
    ]
}

pub(crate) fn copy_cases() -> Vec<Case> {
    let versioned = || started(Start::Versioned);
    vec![
        case("copy", versioned(), |name| Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/obj"))),
        case("copy a version", versioned(), |name| Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/obj?versionId=null"))),
        case("copy with new metadata", versioned(), |name| {
            Req::put(&format!("{name}/copy"))
                .header("x-amz-copy-source", &format!("/{name}/obj"))
                .header("x-amz-metadata-directive", "REPLACE")
                .header("x-amz-tagging-directive", "REPLACE")
                .header("x-amz-tagging", "a=b")
                .header("x-amz-meta-new", "1")
                .header("x-amz-storage-class", "REDUCED_REDUNDANCY")
        }),
        case("copy onto itself", versioned(), |name| {
            Req::put(&format!("{name}/obj")).header("x-amz-copy-source", &format!("/{name}/obj")).header("x-amz-metadata-directive", "REPLACE").header("x-amz-meta-new", "1")
        }),
        case("copy with conditions", versioned(), |name| {
            Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/obj")).header("x-amz-copy-source-if-match", "\"nope\"")
        }),
        case("copy with a source in other conditions", versioned(), |name| {
            Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/obj")).header("x-amz-copy-source-if-none-match", "\"nope\"").header("x-amz-copy-source-if-modified-since", "Wed, 21 Oct 2015 07:28:00 GMT")
        }),
        case("copy into encryption", versioned(), |name| {
            Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/obj")).header("x-amz-server-side-encryption", "AES256")
        }),
        case("copy into a customer key", versioned(), |name| {
            Req::put(&format!("{name}/copy"))
                .header("x-amz-copy-source", &format!("/{name}/obj"))
                .header("x-amz-server-side-encryption-customer-algorithm", "AES256")
                .header("x-amz-server-side-encryption-customer-key", SSEC_KEY)
                .header("x-amz-server-side-encryption-customer-key-MD5", SSEC_MD5)
        }),
        case("copy from an encrypted source", after(Start::Versioned, vec![Box::new(|name| {
            Req::put(&format!("{name}/sealed"))
                .header("x-amz-server-side-encryption-customer-algorithm", "AES256")
                .header("x-amz-server-side-encryption-customer-key", SSEC_KEY)
                .header("x-amz-server-side-encryption-customer-key-MD5", SSEC_MD5)
                .body("secret")
        })]), |name| {
            Req::put(&format!("{name}/copy"))
                .header("x-amz-copy-source", &format!("/{name}/sealed"))
                .header("x-amz-copy-source-server-side-encryption-customer-algorithm", "AES256")
                .header("x-amz-copy-source-server-side-encryption-customer-key", SSEC_KEY)
                .header("x-amz-copy-source-server-side-encryption-customer-key-MD5", SSEC_MD5)
        }),
        case("rotate the key of an encrypted object", after(Start::Versioned, vec![Box::new(|name| {
            Req::put(&format!("{name}/sealed"))
                .header("x-amz-server-side-encryption-customer-algorithm", "AES256")
                .header("x-amz-server-side-encryption-customer-key", SSEC_KEY)
                .header("x-amz-server-side-encryption-customer-key-MD5", SSEC_MD5)
                .body("secret")
        })]), |name| {
            Req::put(&format!("{name}/sealed"))
                .header("x-amz-copy-source", &format!("/{name}/sealed"))
                .header("x-amz-metadata-directive", "REPLACE")
                .header("x-amz-meta-new", "1")
                .header("x-amz-server-side-encryption-customer-algorithm", "AES256")
                .header("x-amz-server-side-encryption-customer-key", SSEC_KEY)
                .header("x-amz-server-side-encryption-customer-key-MD5", SSEC_MD5)
                .header("x-amz-copy-source-server-side-encryption-customer-algorithm", "AES256")
                .header("x-amz-copy-source-server-side-encryption-customer-key", SSEC_KEY)
                .header("x-amz-copy-source-server-side-encryption-customer-key-MD5", SSEC_MD5)
        }),
        case("copy of a compressed object", after(Start::Versioned, vec![Box::new(|name| Req::put(&format!("{name}/big.txt")).header("content-type", "text/plain").body("b".repeat(6000)))]), |name| {
            Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/big.txt"))
        }),
        case("copy with a checksum", versioned(), |name| {
            Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/obj")).header("x-amz-checksum-algorithm", "SHA256")
        }),
        case("copy of an absent object", versioned(), |name| Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/absent"))),
        case("copy under a lock", started(Start::Locked), |name| {
            Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/obj")).header("x-amz-object-lock-mode", "GOVERNANCE").header("x-amz-object-lock-retain-until-date", "2037-01-01T00:00:00.000Z")
        }),
    ]
}

pub(crate) fn multipart_cases() -> Vec<Case> {
    vec![
        case("create upload", started(Start::Versioned), |name| Req::post(&format!("{name}/big")).query("uploads", "")),
        case("create upload with options", started(Start::Versioned), |name| {
            Req::post(&format!("{name}/big")).query("uploads", "").header("x-amz-meta-a", "1").header("x-amz-tagging", "a=b").header("x-amz-server-side-encryption", "AES256")
        }),
        case("create upload with a customer key", started(Start::Locked), |name| {
            Req::post(&format!("{name}/big"))
                .query("uploads", "")
                .header("x-amz-server-side-encryption-customer-algorithm", "AES256")
                .header("x-amz-server-side-encryption-customer-key", SSEC_KEY)
                .header("x-amz-server-side-encryption-customer-key-MD5", SSEC_MD5)
        }),
        case("upload a part", upload_seed(false), |name| Req::put(&format!("{name}/big")).query("partNumber", "1").query("uploadId", &upload_of(name)).body("part data")),
        case("upload a part again", upload_seed(true), |name| Req::put(&format!("{name}/big")).query("partNumber", "1").query("uploadId", &upload_of(name)).body("other part data")),
        case("copy a part", upload_seed(false), |name| {
            Req::put(&format!("{name}/big")).query("partNumber", "1").query("uploadId", &upload_of(name)).header("x-amz-copy-source", &format!("/{name}/obj"))
        }),
        case("copy a range of an object as a part", upload_seed(false), |name| {
            Req::put(&format!("{name}/big")).query("partNumber", "2").query("uploadId", &upload_of(name)).header("x-amz-copy-source", &format!("/{name}/obj")).header("x-amz-copy-source-range", "bytes=1-4")
        }),
        case("list parts", upload_seed(true), |name| Req::get(&format!("{name}/big")).query("uploadId", &upload_of(name))),
        case("list parts after a marker", upload_seed(true), |name| Req::get(&format!("{name}/big")).query("uploadId", &upload_of(name)).query("part-number-marker", "0").query("max-parts", "1")),
        case("abort upload", upload_seed(true), |name| Req::delete(&format!("{name}/big")).query("uploadId", &upload_of(name))),
        case("complete upload", upload_seed(true), |name| Req::post(&format!("{name}/big")).query("uploadId", &upload_of(name)).body(complete_of(name))),
        case("list uploads of a prefix", upload_seed(true), |name| Req::get(name).query("uploads", "").query("prefix", "b").query("max-uploads", "1")),
    ]
}

#[test]
fn a_bucket_operation_survives_every_method_of_the_object_layer_failing() {
    run(async {
        let site = site().await;
        for cold in [false, true] {
            site.cold.set(cold);
            site.all_methods(bucket_cases(), &[0]).await;
        }
    });
}

#[test]
fn an_object_operation_survives_every_method_of_the_object_layer_failing() {
    run(async {
        let site = site().await;
        site.all_methods(object_cases(), &[0, 1]).await;
        site.cold.set(true);
        site.all_methods(object_cases(), &[0]).await;
    });
}

#[test]
fn a_copy_survives_every_method_of_the_object_layer_failing() {
    run(async {
        let site = site().await;
        site.all_methods(copy_cases(), &[0, 1]).await;
    });
}

#[test]
fn a_multipart_operation_survives_every_method_of_the_object_layer_failing() {
    run(async {
        let site = site().await;
        site.all_methods(multipart_cases(), &[0, 1]).await;
        site.cold.set(true);
        site.all_methods(multipart_cases(), &[0]).await;
        let _ = StatusCode::OK;
    });
}

/// The requests of the surface on a server set up in another way (compression of objects, no key service, no TLS), every storage call failing in turn.
async fn on_a_server(setup: Setup) {
    let site = site_with(setup).await;
    site.all_calls(object_cases()).await;
    site.all_calls(copy_cases()).await;
    site.all_calls(multipart_cases()).await;
    site.all_calls(list_cases()).await;
}

#[test]
fn the_surface_survives_failing_calls_when_objects_are_compressed() {
    run(on_a_server(Setup { compression: true, ..Setup::full() }));
}

#[test]
fn the_surface_survives_failing_calls_without_a_key_service() {
    run(on_a_server(Setup { kms: false, ..Setup::full() }));
}

#[test]
fn the_surface_survives_failing_calls_over_plain_http() {
    run(on_a_server(Setup { tls: false, ..Setup::full() }));
}

#[test]
fn the_surface_survives_failing_calls_with_every_request_as_it_is() {
    run(on_a_server(Setup::full()));
}
