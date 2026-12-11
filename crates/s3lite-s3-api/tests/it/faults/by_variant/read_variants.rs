use super::*;

/// A finished upload of `big` (text of five thousand bytes in one part) created with the `create` headers, whose
/// parts are sent with the `part` headers.
pub(crate) fn finished_upload(key: &'static str, create: Headers, part: Headers) -> Seed {
    Box::new(move |gateway, name| {
        Box::pin(async move {
            prepare(gateway, &name, Start::Versioned).await;
            let upload = with_headers(Req::post(&format!("{name}/{key}")).query("uploads", ""), create).send(gateway).await;
            let id = upload.element("UploadId").unwrap_or_default();
            let mut listed = String::new();
            for number in 1..=1 {
                let body = "the quick brown fox jumps over the lazy dog\n".repeat(120);
                let sent = with_headers(Req::put(&format!("{name}/{key}")).query("partNumber", &number.to_string()).query("uploadId", &id), part).body(body).send(gateway).await;
                listed.push_str(&format!("<Part><PartNumber>{number}</PartNumber><ETag>{}</ETag></Part>", sent.header("etag")));
            }
            let body = format!("<CompleteMultipartUpload>{listed}</CompleteMultipartUpload>");
            let done = with_headers(Req::post(&format!("{name}/{key}")).query("uploadId", &id), part).body(body).send(gateway).await;
            let plain = !gateway.state.cells.rt.is_tls.load(std::sync::atomic::Ordering::SeqCst) || gateway.state.cells.cfg.kms.svc_arc().is_err();
            assert!(plain || done.status.is_success(), "{}", done.shown());
        })
    })
}

pub(crate) fn read_variants() -> Vec<Case> {
    const ATTRIBUTES: Headers = &[("x-amz-object-attributes", "ETag,ObjectSize,StorageClass,Checksum,ObjectParts")];
    const PAGED: Headers = &[("x-amz-object-attributes", "ObjectParts"), ("x-amz-max-parts", "1"), ("x-amz-part-number-marker", "0")];
    const LATER: Headers = &[("x-amz-object-attributes", "ObjectParts"), ("x-amz-part-number-marker", "1")];
    const UNKNOWN: Headers = &[("x-amz-object-attributes", "NoSuchAttribute")];
    const NOT_A_MARKER: Headers = &[("x-amz-object-attributes", "ObjectParts"), ("x-amz-part-number-marker", "-1")];
    const BAD_MAX: Headers = &[("x-amz-object-attributes", "ObjectParts"), ("x-amz-max-parts", "-5")];
    let read = |key: &'static str, query: &'static str, value: &'static str, headers: Headers| {
        move |name: &str| {
            let request = Req::get(&format!("{name}/{key}"));
            let request = if query.is_empty() { request } else { request.query(query, value) };
            with_headers(request, headers)
        }
    };
    let head = |key: &'static str, query: &'static str, value: &'static str, headers: Headers| {
        move |name: &str| {
            let request = Req::head(&format!("{name}/{key}"));
            let request = if query.is_empty() { request } else { request.query(query, value) };
            with_headers(request, headers)
        }
    };
    vec![
        case("attributes of a multipart object", finished_upload("big", NONE, NONE), read("big", "attributes", "", ATTRIBUTES)),
        case("attributes of a multipart object by pages", finished_upload("big", NONE, NONE), read("big", "attributes", "", PAGED)),
        case("attributes of a multipart object from a part", finished_upload("big", NONE, NONE), read("big", "attributes", "", LATER)),
        case("attributes with a name that is not known", finished_upload("big", NONE, NONE), read("big", "attributes", "", UNKNOWN)),
        case("attributes with a marker that is not valid", finished_upload("big", NONE, NONE), read("big", "attributes", "", NOT_A_MARKER)),
        case("attributes with a number of parts that is not valid", finished_upload("big", NONE, NONE), read("big", "attributes", "", BAD_MAX)),
        case("attributes of a multipart customer key object", finished_upload("big", SSEC, SSEC), read("big", "attributes", "", &[("x-amz-object-attributes", "ObjectParts,ETag,ObjectSize"), ("x-amz-server-side-encryption-customer-algorithm", "AES256"), ("x-amz-server-side-encryption-customer-key", SSEC_KEY), ("x-amz-server-side-encryption-customer-key-MD5", SSEC_MD5)])),
        case("attributes of a multipart customer key object without the key", finished_upload("big", SSEC, SSEC), read("big", "attributes", "", ATTRIBUTES)),
        case("attributes of a multipart managed key object", finished_upload("big", SSE_S3, NONE), read("big", "attributes", "", ATTRIBUTES)),
        case("attributes of a multipart compressed object", finished_upload("big.txt", TEXT, TEXT), read("big.txt", "attributes", "", ATTRIBUTES)),
        case("attributes of a multipart object with a checksum", finished_upload("big", CRC, NONE), read("big", "attributes", "", ATTRIBUTES)),
        case("attributes of a version", sources(), |name| Req::get(&format!("{name}/plain.txt")).query("attributes", "").query("versionId", "00000000-0000-0000-0000-000000000000").header("x-amz-object-attributes", "ETag")),
        case("get a part of a multipart object", finished_upload("big", NONE, NONE), read("big", "partNumber", "1", NONE)),
        case("get a part that is not there", finished_upload("big", NONE, NONE), read("big", "partNumber", "9", NONE)),
        case("head a part of a multipart object", finished_upload("big", NONE, NONE), head("big", "partNumber", "1", NONE)),
        case("get a range of a multipart object", finished_upload("big", NONE, NONE), read("big", "", "", &[("range", "bytes=3000-9000")])),
        case("get a range that is not valid", finished_upload("big", NONE, NONE), read("big", "", "", &[("range", "bytes=90000-99000")])),
        case("get a range from the end", finished_upload("big", NONE, NONE), read("big", "", "", &[("range", "bytes=-100")])),
        case("get a part of a customer key multipart object", finished_upload("big", SSEC, SSEC), read("big", "partNumber", "1", SSEC)),
        case("get a range of a customer key multipart object", finished_upload("big", SSEC, SSEC), read("big", "", "", &[("range", "bytes=5-3000"), ("x-amz-server-side-encryption-customer-algorithm", "AES256"), ("x-amz-server-side-encryption-customer-key", SSEC_KEY), ("x-amz-server-side-encryption-customer-key-MD5", SSEC_MD5)])),
        case("get a customer key multipart object without the key", finished_upload("big", SSEC, SSEC), read("big", "", "", NONE)),
        case("get a customer key multipart object with another key", finished_upload("big", SSEC, SSEC), read("big", "", "", OTHER)),
        case("head a customer key multipart object", finished_upload("big", SSEC, SSEC), head("big", "", "", SSEC)),
        case("head a customer key multipart object without the key", finished_upload("big", SSEC, SSEC), head("big", "", "", NONE)),
        case("get a managed key multipart object", finished_upload("big", SSE_S3, NONE), read("big", "partNumber", "1", NONE)),
        case("get a kms multipart object", finished_upload("big", KMS, NONE), read("big", "", "", &[("range", "bytes=100-6000")])),
        case("get a compressed multipart object", finished_upload("big.txt", TEXT, TEXT), read("big.txt", "", "", &[("range", "bytes=100-6000")])),
        case("get a part of a compressed multipart object", finished_upload("big.txt", TEXT, TEXT), read("big.txt", "partNumber", "1", NONE)),
        case("head a compressed multipart object", finished_upload("big.txt", TEXT, TEXT), head("big.txt", "", "", NONE)),
        case("get with a checksum mode", finished_upload("big", CRC, NONE), read("big", "", "", &[("x-amz-checksum-mode", "ENABLED")])),
        case("get a part with a checksum mode", finished_upload("big", CRC, NONE), read("big", "partNumber", "1", &[("x-amz-checksum-mode", "ENABLED")])),
        case("get with the headers of an answer", sources(), |name| {
            Req::get(&format!("{name}/plain.txt"))
                .query("response-content-type", "text/csv")
                .query("response-content-disposition", "attachment")
                .query("response-content-encoding", "gzip")
                .query("response-content-language", "fr")
                .query("response-cache-control", "no-store")
                .query("response-expires", "Wed, 21 Oct 2037 07:28:00 GMT")
        }),
        case("get with conditions that hold", sources(), |name| {
            Req::get(&format!("{name}/plain.txt")).header("if-match", "*").header("if-unmodified-since", "Wed, 21 Oct 2037 07:28:00 GMT")
        }),
        case("get with a condition that says not modified", sources(), |name| {
            Req::get(&format!("{name}/plain.txt")).header("if-modified-since", "Wed, 21 Oct 2037 07:28:00 GMT")
        }),
        case("head with conditions", sources(), |name| Req::head(&format!("{name}/plain.txt")).header("if-none-match", "*")),
        case("get a customer key object with a key it does not need", sources(), |name| with_headers(Req::get(&format!("{name}/plain.txt")), SSEC)),
        case("get a customer key object", sources(), |name| with_headers(Req::get(&format!("{name}/sealed")), SSEC)),
        case("get a customer key object without the key", sources(), |name| Req::get(&format!("{name}/sealed"))),
        case("get a managed key object", sources(), |name| Req::get(&format!("{name}/managed"))),
        case("get an object of the key service", sources(), |name| Req::get(&format!("{name}/kms"))),
        case("get an object with a checksum", sources(), |name| Req::get(&format!("{name}/summed")).header("x-amz-checksum-mode", "ENABLED")),
        case("head an object with a checksum", sources(), |name| Req::head(&format!("{name}/summed")).header("x-amz-checksum-mode", "ENABLED")),
        case("get an object with tags", sources(), |name| Req::get(&format!("{name}/tagged"))),
        case("get a retained object", after(Start::Locked, vec![Box::new(|name| Req::put(&format!("{name}/obj")).query("retention", "").body("<Retention><Mode>GOVERNANCE</Mode><RetainUntilDate>2037-01-01T00:00:00.000Z</RetainUntilDate></Retention>").with_md5())]), |name| Req::get(&format!("{name}/obj")).query("retention", "")),
        case("get a legal hold", after(Start::Locked, vec![Box::new(|name| Req::put(&format!("{name}/obj")).query("legal-hold", "").body("<LegalHold><Status>ON</Status></LegalHold>").with_md5())]), |name| Req::get(&format!("{name}/obj")).query("legal-hold", "")),
        case("delete a held object", after(Start::Locked, vec![Box::new(|name| Req::put(&format!("{name}/obj")).query("legal-hold", "").body("<LegalHold><Status>ON</Status></LegalHold>").with_md5())]), |name| Req::delete(&format!("{name}/obj")).query("versionId", "null")),
        case("put a retention that is shorter", after(Start::Locked, vec![Box::new(|name| Req::put(&format!("{name}/obj")).query("retention", "").body("<Retention><Mode>GOVERNANCE</Mode><RetainUntilDate>2037-01-01T00:00:00.000Z</RetainUntilDate></Retention>").with_md5())]), |name| {
            Req::put(&format!("{name}/obj")).query("retention", "").body("<Retention><Mode>GOVERNANCE</Mode><RetainUntilDate>2036-01-01T00:00:00.000Z</RetainUntilDate></Retention>").with_md5()
        }),
        case("put a retention that is shorter with the bypass", after(Start::Locked, vec![Box::new(|name| Req::put(&format!("{name}/obj")).query("retention", "").body("<Retention><Mode>GOVERNANCE</Mode><RetainUntilDate>2037-01-01T00:00:00.000Z</RetainUntilDate></Retention>").with_md5())]), |name| {
            Req::put(&format!("{name}/obj")).query("retention", "").header("x-amz-bypass-governance-retention", "true").body("<Retention><Mode>GOVERNANCE</Mode><RetainUntilDate>2036-01-01T00:00:00.000Z</RetainUntilDate></Retention>").with_md5()
        }),
        case("put a retention that is compliance", locked_objects(), |name| {
            Req::put(&format!("{name}/obj")).query("retention", "").body("<Retention><Mode>COMPLIANCE</Mode><RetainUntilDate>2037-01-01T00:00:00.000Z</RetainUntilDate></Retention>").with_md5()
        }),
        case("put a retention that is in the past", locked_objects(), |name| {
            Req::put(&format!("{name}/obj")).query("retention", "").body("<Retention><Mode>GOVERNANCE</Mode><RetainUntilDate>2001-01-01T00:00:00.000Z</RetainUntilDate></Retention>").with_md5()
        }),
        case("put a retention without a mode", locked_objects(), |name| {
            Req::put(&format!("{name}/obj")).query("retention", "").body("<Retention><RetainUntilDate>2037-01-01T00:00:00.000Z</RetainUntilDate></Retention>").with_md5()
        }),
        case("put a retention that is empty", locked_objects(), |name| Req::put(&format!("{name}/obj")).query("retention", "").body("<Retention></Retention>").with_md5()),
        case("put a retention on a version", locked_objects(), |name| {
            Req::put(&format!("{name}/obj")).query("retention", "").query("versionId", "00000000-0000-0000-0000-000000000000").body("<Retention><Mode>GOVERNANCE</Mode><RetainUntilDate>2037-01-01T00:00:00.000Z</RetainUntilDate></Retention>").with_md5()
        }),
        case("put a retention without a digest", locked_objects(), |name| {
            Req::put(&format!("{name}/obj")).query("retention", "").body("<Retention><Mode>GOVERNANCE</Mode><RetainUntilDate>2037-01-01T00:00:00.000Z</RetainUntilDate></Retention>")
        }),
        case("put a retention on an object that is not there", locked_objects(), |name| {
            Req::put(&format!("{name}/absent")).query("retention", "").body("<Retention><Mode>GOVERNANCE</Mode><RetainUntilDate>2037-01-01T00:00:00.000Z</RetainUntilDate></Retention>").with_md5()
        }),
        case("put a legal hold that is not valid", locked_objects(), |name| Req::put(&format!("{name}/obj")).query("legal-hold", "").body("<LegalHold><Status>MAYBE</Status></LegalHold>").with_md5()),
        case("put a legal hold that is off", locked_objects(), |name| Req::put(&format!("{name}/obj")).query("legal-hold", "").body("<LegalHold><Status>OFF</Status></LegalHold>").with_md5()),
        case("put a legal hold without a digest", locked_objects(), |name| Req::put(&format!("{name}/obj")).query("legal-hold", "").body("<LegalHold><Status>ON</Status></LegalHold>")),
        case("put a legal hold on an object that is not there", locked_objects(), |name| Req::put(&format!("{name}/absent")).query("legal-hold", "").body("<LegalHold><Status>ON</Status></LegalHold>").with_md5()),
        case("get a legal hold of an object that is not there", locked_objects(), |name| Req::get(&format!("{name}/absent")).query("legal-hold", "")),
        case("get a retention of an object that is not there", locked_objects(), |name| Req::get(&format!("{name}/absent")).query("retention", "")),
    ]
}

fn locked_objects() -> Seed {
    started(Start::Locked)
}

#[test]
fn the_reads_survive_every_method_of_the_object_layer_failing() {
    run(async {
        site().await.all_methods(read_variants(), &[0]).await;
    });
}

#[test]
fn the_reads_survive_a_failing_call() {
    run(async {
        site().await.all_calls(read_variants()).await;
    });
}

#[test]
fn the_reads_survive_a_failing_call_when_objects_are_compressed() {
    run(async {
        let site = site_with(Setup { compression: true, ..Setup::full() }).await;
        site.all_calls(read_variants()).await;
        site.all_methods(read_variants(), &[0]).await;
    });
}

#[test]
fn the_reads_survive_a_failing_call_without_a_key_service_and_without_tls() {
    run(async {
        site_with(Setup { kms: false, tls: false, ..Setup::full() }).await.all_calls(read_variants()).await;
    });
}
