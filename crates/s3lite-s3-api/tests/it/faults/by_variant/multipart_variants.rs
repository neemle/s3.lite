use super::*;

pub(crate) fn variant_cases() -> Vec<Case> {
    let complete_with = |checksum: &'static str| {
        move |name: &str| {
            Req::post(&format!("{name}/big")).query("uploadId", &upload_of(name)).body(complete_of(name).replace("</ETag>", &format!("</ETag><ChecksumSHA256>{checksum}</ChecksumSHA256>")))
        }
    };
    vec![
        case("part of a customer key upload", upload_with("big", SSEC, None), part(SSEC)),
        case("part of a customer key upload without the key", upload_with("big", SSEC, None), part(NONE)),
        case("part of a customer key upload with another key", upload_with("big", SSEC, None), part(OTHER)),
        case("second part of a customer key upload", upload_with("big", SSEC, Some(SSEC)), part(SSEC)),
        case("complete a customer key upload", upload_with("big", SSEC, Some(SSEC)), complete(SSEC)),
        case("complete a customer key upload without the key", upload_with("big", SSEC, Some(SSEC)), complete(NONE)),
        case("list the parts of a customer key upload", upload_with("big", SSEC, Some(SSEC)), list(SSEC)),
        case("list the parts of a customer key upload without the key", upload_with("big", SSEC, Some(SSEC)), list(NONE)),
        case("part of a managed key upload", upload_with("big", SSE_S3, None), part(NONE)),
        case("part of a managed key upload with a key", upload_with("big", SSE_S3, None), part(SSEC)),
        case("complete a managed key upload", upload_with("big", SSE_S3, Some(NONE)), complete(NONE)),
        case("part of a kms upload", upload_with("big", KMS, None), part(NONE)),
        case("complete a kms upload", upload_with("big", KMS, Some(NONE)), complete(NONE)),
        case("list the parts of a kms upload", upload_with("big", KMS, Some(NONE)), list(NONE)),
        case("part of a compressed upload", upload_with("big.txt", TEXT, None), |name| {
            Req::put(&format!("{name}/big.txt")).query("partNumber", "1").query("uploadId", &upload_of(name)).header("content-type", "text/plain").body("some data ".repeat(300))
        }),
        case("complete a compressed upload", upload_with("big.txt", TEXT, Some(TEXT)), |name| {
            Req::post(&format!("{name}/big.txt")).query("uploadId", &upload_of(name)).body(complete_of(name))
        }),
        case("part of an upload with a checksum", upload_with("big", SHA, None), part(SHA_PART)),
        case("part of an upload with a checksum and none given", upload_with("big", SHA, None), part(NONE)),
        case("part of an upload with a wrong checksum", upload_with("big", SHA, None), part(WRONG_PART)),
        case("part of an upload with another checksum", upload_with("big", SHA, None), part(OTHER_PART)),
        case("complete an upload with a checksum", upload_with("big", SHA, Some(SHA_PART)), complete_with(SHA256_OF_PART)),
        case("complete an upload with a wrong checksum", upload_with("big", SHA, Some(SHA_PART)), complete_with(WRONG_SHA256)),
        case("complete a full object checksum upload", upload_with("big", CRC, Some(NONE)), complete(NONE)),
        case("complete a composite checksum upload", upload_with("big", COMPOSITE, Some(CRC_PART)), complete(NONE)),
        case("part with a streamed body", upload_with("big", NONE, None), |name| {
            Req::put(&format!("{name}/big"))
                .query("partNumber", "1")
                .query("uploadId", &upload_of(name))
                .signing(crate::tests::request::Signing::Streaming { chunk: 8, tamper: false })
                .body("streamed part data of some size")
        }),
        case("part with a copy source", upload_with("big", NONE, None), |name| {
            Req::put(&format!("{name}/big")).query("partNumber", "1").query("uploadId", &upload_of(name)).header("x-amz-copy-source", "/a/b").body("x")
        }),
        case("part with a wrong digest", upload_with("big", NONE, None), |name| {
            Req::put(&format!("{name}/big")).query("partNumber", "1").query("uploadId", &upload_of(name)).header("content-md5", "AAAAAAAAAAAAAAAAAAAAAA==").body("some data")
        }),
        case("part with a number that is not valid", upload_with("big", NONE, None), |name| {
            Req::put(&format!("{name}/big")).query("partNumber", "0").query("uploadId", &upload_of(name)).body("x")
        }),
        case("part with a number that is too large", upload_with("big", NONE, None), |name| {
            Req::put(&format!("{name}/big")).query("partNumber", "10001").query("uploadId", &upload_of(name)).body("x")
        }),
        case("part of an upload that is not there", started(Start::Bucket), |name| Req::put(&format!("{name}/big")).query("partNumber", "1").query("uploadId", "nosuchupload").body("x")),
        case(
            "copy a part of a customer key object",
            sources_and_upload(NONE),
            |name| {
                with_headers(Req::put(&format!("{name}/big")).query("partNumber", "1").query("uploadId", &upload_of(name)).header("x-amz-copy-source", &format!("/{name}/sealed")), SOURCE_SSEC)
            },
        ),
        case("copy a part into a customer key upload", upload_with("big", SSEC, None), copy_part("big", SSEC)),
        case("copy a part into a managed key upload", upload_with("big", SSE_S3, None), copy_part("big", NONE)),
        case("copy a part into a kms upload", upload_with("big", KMS, None), copy_part("big", NONE)),
        case("copy a part into a compressed upload", upload_with("big.txt", TEXT, None), copy_part("big.txt", NONE)),
        case("copy a part with a checksum", upload_with("big", SHA, None), copy_part("big", NONE)),
        case("copy a range that is not valid as a part", upload_with("big", NONE, None), copy_part("big", &[("x-amz-copy-source-range", "bytes=50-99")])),
        case("copy a range that is malformed as a part", upload_with("big", NONE, None), copy_part("big", &[("x-amz-copy-source-range", "chunks=1-2")])),
        case("copy a suffix range as a part", upload_with("big", NONE, None), copy_part("big", &[("x-amz-copy-source-range", "bytes=-5")])),
        case("copy a range with no end as a part", upload_with("big", NONE, None), copy_part("big", &[("x-amz-copy-source-range", "bytes=5-")])),
        case("copy a range that ends past the source as a part", upload_with("big", NONE, None), copy_part("big", &[("x-amz-copy-source-range", "bytes=0-9999999")])),
        case("copy a part with conditions", upload_with("big", NONE, None), copy_part("big", &[("x-amz-copy-source-if-match", "\"nope\"")])),
        case("copy a part with a source that is not valid", upload_with("big", NONE, None), |name| {
            Req::put(&format!("{name}/big")).query("partNumber", "1").query("uploadId", &upload_of(name)).header("x-amz-copy-source", "/")
        }),
    ]
}

#[test]
fn the_variants_of_a_multipart_upload_survive_every_method_of_the_object_layer_failing() {
    run(async {
        let site = site().await;
        site.all_methods(variant_cases(), &[0]).await;
    });
}

#[test]
fn the_variants_of_a_multipart_upload_survive_a_failing_call() {
    run(async {
        site().await.all_calls(variant_cases()).await;
    });
}

#[test]
fn the_variants_of_a_multipart_upload_survive_a_failing_call_when_objects_are_compressed() {
    run(async {
        site_with(Setup { compression: true, ..Setup::full() }).await.all_calls(variant_cases()).await;
    });
}

#[test]
fn the_variants_of_a_multipart_upload_survive_a_failing_call_without_a_key_service_and_without_tls() {
    run(async {
        site_with(Setup { kms: false, tls: false, ..Setup::full() }).await.all_calls(variant_cases()).await;
    });
}
