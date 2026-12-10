use super::*;

const WRONG_HEX: &str = "0000000000000000000000000000000000000000000000000000000000000000";

pub(crate) fn digest_variants() -> Vec<Case> {
    let put = |headers: Headers| move |name: &str| with_headers(Req::put(&format!("{name}/new")), headers).body("some data");
    let put_part = |headers: Headers| move |name: &str| with_headers(Req::put(&format!("{name}/big")).query("partNumber", "1").query("uploadId", &upload_of(name)), headers).body("some data");
    vec![
        case("put with a digest of the body that is not hex", started(Start::Bucket), put(&[("x-amz-content-sha256", "not-hex")])),
        case("put with a digest of the body that is wrong", started(Start::Bucket), put(&[("x-amz-content-sha256", WRONG_HEX)])),
        case("put with a digest of the content that is not base64", started(Start::Bucket), put(&[("content-md5", "!!!!")])),
        case("put with a digest of the content that is wrong", started(Start::Bucket), put(&[("content-md5", "AAAAAAAAAAAAAAAAAAAAAA==")])),
        case("put with a checksum that is not base64", started(Start::Bucket), put(&[("x-amz-checksum-crc32", "!!!!")])),
        case("put with a checksum of another size", started(Start::Bucket), put(&[("x-amz-checksum-sha256", "AAAA")])),
        case("put with two checksums", started(Start::Bucket), put(&[("x-amz-checksum-crc32", "AAAAAA=="), ("x-amz-checksum-sha256", WRONG_SHA256)])),
        case("put with a checksum algorithm and another checksum", started(Start::Bucket), put(&[("x-amz-sdk-checksum-algorithm", "SHA256"), ("x-amz-checksum-crc32", "AAAAAA==")])),
        case("put with a checksum algorithm that is not known", started(Start::Bucket), put(&[("x-amz-sdk-checksum-algorithm", "ROT13")])),
        case("put with a checksum type", started(Start::Bucket), put(&[("x-amz-checksum-algorithm", "CRC32"), ("x-amz-checksum-type", "FULL_OBJECT")])),
        case("put with a checksum that is right", started(Start::Bucket), put(&[("x-amz-checksum-crc32", "2cLpHg==")])),
        case("put with a decoded length that is not a number", started(Start::Bucket), put(&[("x-amz-decoded-content-length", "many"), ("content-encoding", "aws-chunked")])),
        case("put with a decoded length that is too large", started(Start::Bucket), put(&[("x-amz-decoded-content-length", "99999999999999"), ("content-encoding", "aws-chunked")])),
        case("put with a checksum trailer that is wrong", started(Start::Bucket), |name| {
            Req::put(&format!("{name}/new")).signing(crate::tests::request::Signing::UnsignedTrailer { trailer: vec![("x-amz-checksum-crc32".to_string(), "AAAAAA==".to_string())] }).body("some data")
        }),
        case("put with a checksum trailer that is right", started(Start::Bucket), |name| {
            Req::put(&format!("{name}/new")).signing(crate::tests::request::Signing::UnsignedTrailer { trailer: vec![("x-amz-checksum-crc32".to_string(), "2cLpHg==".to_string())] }).body("some data")
        }),
        case("put with a checksum trailer that is not valid", started(Start::Bucket), |name| {
            Req::put(&format!("{name}/new")).signing(crate::tests::request::Signing::UnsignedTrailer { trailer: vec![("x-amz-checksum-crc32".to_string(), "!!".to_string())] }).body("some data")
        }),
        case("put with a streamed body that is tampered", started(Start::Bucket), |name| {
            Req::put(&format!("{name}/new")).signing(crate::tests::request::Signing::Streaming { chunk: 4, tamper: true }).body("some data of some size")
        }),
        case("put of a part with a digest of the body that is not hex", upload_with("big", NONE, None), put_part(&[("x-amz-content-sha256", "not-hex")])),
        case("put of a part with a digest of the body that is wrong", upload_with("big", NONE, None), put_part(&[("x-amz-content-sha256", WRONG_HEX)])),
        case("put of a part with a checksum that is not base64", upload_with("big", SHA, None), put_part(&[("x-amz-checksum-sha256", "!!!!")])),
        case("put of a part with a digest of the content that is not base64", upload_with("big", NONE, None), put_part(&[("content-md5", "!!!!")])),
        case("put of a part of a compressed upload with a wrong digest", upload_with("big.txt", TEXT, None), |name| {
            Req::put(&format!("{name}/big.txt")).query("partNumber", "1").query("uploadId", &upload_of(name)).header("content-md5", "AAAAAAAAAAAAAAAAAAAAAA==").body("some data ".repeat(300))
        }),
        case("put of a part of a compressed upload with a wrong checksum", upload_with("big.txt", TEXT, None), |name| {
            Req::put(&format!("{name}/big.txt")).query("partNumber", "1").query("uploadId", &upload_of(name)).header("x-amz-checksum-sha256", WRONG_SHA256).body("some data ".repeat(300))
        }),
        case("put of a part of a customer key upload with a wrong checksum", upload_with("big", SSEC, None), |name| {
            with_headers(Req::put(&format!("{name}/big")).query("partNumber", "1").query("uploadId", &upload_of(name)).header("x-amz-checksum-sha256", WRONG_SHA256), SSEC).body("some data")
        }),
        case("put of a compressible object with a wrong digest", started(Start::Bucket), |name| {
            Req::put(&format!("{name}/new.txt")).header("content-md5", "AAAAAAAAAAAAAAAAAAAAAA==").body("some data ".repeat(600))
        }),
        case("put of a compressible object with a wrong checksum", started(Start::Bucket), |name| {
            Req::put(&format!("{name}/new.txt")).header("x-amz-checksum-sha256", WRONG_SHA256).body("some data ".repeat(600))
        }),
        case("put of an encrypted object with a wrong checksum", started(Start::Bucket), |name| {
            with_headers(Req::put(&format!("{name}/new")).header("x-amz-checksum-sha256", WRONG_SHA256), SSE_S3).body("some data")
        }),
        case("put of an object with a customer key and a wrong digest", started(Start::Bucket), |name| {
            with_headers(Req::put(&format!("{name}/new")).header("content-md5", "AAAAAAAAAAAAAAAAAAAAAA=="), SSEC).body("some data")
        }),
        case("put of an object with a customer key whose digest is wrong", started(Start::Bucket), |name| {
            Req::put(&format!("{name}/new"))
                .header("x-amz-server-side-encryption-customer-algorithm", "AES256")
                .header("x-amz-server-side-encryption-customer-key", SSEC_KEY)
                .header("x-amz-server-side-encryption-customer-key-MD5", "AAAAAAAAAAAAAAAAAAAAAA==")
                .body("some data")
        }),
        case("put of an object with a customer key of another size", started(Start::Bucket), |name| {
            Req::put(&format!("{name}/new")).header("x-amz-server-side-encryption-customer-algorithm", "AES256").header("x-amz-server-side-encryption-customer-key", "QUJD").header("x-amz-server-side-encryption-customer-key-MD5", "AAAAAAAAAAAAAAAAAAAAAA==").body("x")
        }),
        case("put of an object with an algorithm of customer keys that is not known", started(Start::Bucket), |name| {
            Req::put(&format!("{name}/new")).header("x-amz-server-side-encryption-customer-algorithm", "ROT13").body("x")
        }),
        case("put of an object with a key service and a key that is not there", started(Start::Bucket), |name| {
            Req::put(&format!("{name}/new")).header("x-amz-server-side-encryption", "aws:kms").header("x-amz-server-side-encryption-aws-kms-key-id", "no-such-key").body("x")
        }),
        case("put of an object with a context of the key service that is not valid", started(Start::Bucket), |name| {
            Req::put(&format!("{name}/new")).header("x-amz-server-side-encryption", "aws:kms").header("x-amz-server-side-encryption-context", "!!!").body("x")
        }),
        case("put of an object with a method of encryption that is not known", started(Start::Bucket), |name| {
            Req::put(&format!("{name}/new")).header("x-amz-server-side-encryption", "ROT13").body("x")
        }),
        case("put of an object with two methods of encryption", started(Start::Bucket), |name| {
            with_headers(Req::put(&format!("{name}/new")).header("x-amz-server-side-encryption", "AES256"), SSEC).body("x")
        }),
        case("put of an object with a name that is too long", started(Start::Bucket), |name| Req::put(&format!("{name}/{}", "k".repeat(1100))).body("x")),
        case("put of an object with a name of a directory and a body", started(Start::Bucket), |name| Req::put(&format!("{name}/dir/")).body("x")),
        case("put of an object with metadata that is too large", started(Start::Bucket), |name| Req::put(&format!("{name}/new")).header("x-amz-meta-large", &"v".repeat(2200)).body("x")),
        case("put of an object with a storage class that is not valid", started(Start::Bucket), |name| Req::put(&format!("{name}/new")).header("x-amz-storage-class", "COLD").body("x")),
        case("put of an object with tags that are not valid", started(Start::Bucket), |name| Req::put(&format!("{name}/new")).header("x-amz-tagging", "a=b&a=c").body("x")),
        case("put of an object with an expiry that is not a date", started(Start::Bucket), |name| Req::put(&format!("{name}/new")).header("expires", "tomorrow").body("x")),
        case("put with a lock mode and no date", started(Start::Locked), |name| Req::put(&format!("{name}/new")).header("x-amz-object-lock-mode", "GOVERNANCE").body("x")),
        case("put with a lock date in the past", started(Start::Locked), |name| {
            Req::put(&format!("{name}/new")).header("x-amz-object-lock-mode", "GOVERNANCE").header("x-amz-object-lock-retain-until-date", "2001-01-01T00:00:00.000Z").body("x")
        }),
        case("put with a lock on a bucket without one", started(Start::Bucket), |name| {
            Req::put(&format!("{name}/new")).header("x-amz-object-lock-mode", "GOVERNANCE").header("x-amz-object-lock-retain-until-date", "2037-01-01T00:00:00.000Z").body("x")
        }),
        case("put with a lock mode that is not valid", started(Start::Locked), |name| {
            Req::put(&format!("{name}/new")).header("x-amz-object-lock-mode", "SOMETIMES").header("x-amz-object-lock-retain-until-date", "2037-01-01T00:00:00.000Z").body("x")
        }),
        case("put with a hold that is not valid", started(Start::Locked), |name| Req::put(&format!("{name}/new")).header("x-amz-object-lock-legal-hold", "MAYBE").body("x")),
        case("put over a held object", after(Start::Locked, vec![Box::new(|name| Req::put(&format!("{name}/obj")).query("legal-hold", "").body("<LegalHold><Status>ON</Status></LegalHold>").with_md5())]), |name| Req::put(&format!("{name}/obj")).body("again")),
        case("put with an offset to append at", started(Start::Bucket), |name| Req::put(&format!("{name}/new")).header("x-amz-write-offset-bytes", "5").body("some data")),
        case("put without a length", started(Start::Bucket), |name| Req::put(&format!("{name}/new")).length(None).body("some data")),
        case("put with a length that is too large", started(Start::Bucket), |name| Req::put(&format!("{name}/new")).length(Some("9999999999999999")).body("some data")),
        case("put with a length that is not a number", started(Start::Bucket), |name| Req::put(&format!("{name}/new")).length(Some("many")).body("some data")),
        case("put of a part without a length", upload_with("big", NONE, None), |name| Req::put(&format!("{name}/big")).query("partNumber", "1").query("uploadId", &upload_of(name)).length(None).body("x")),
        case("put of a part with a length that is too large", upload_with("big", NONE, None), |name| Req::put(&format!("{name}/big")).query("partNumber", "1").query("uploadId", &upload_of(name)).length(Some("9999999999999999")).body("x")),
        case("put with a condition over an object that is there", sources(), |name| Req::put(&format!("{name}/plain.txt")).header("if-none-match", "*").body("again")),
        case("put with a condition on the tag over an object that is there", sources(), |name| Req::put(&format!("{name}/plain.txt")).header("if-match", "\"0123456789abcdef0123456789abcdef\"").body("again")),
        case("put with a condition over a customer key object", sources(), |name| Req::put(&format!("{name}/sealed")).header("if-match", "\"0123456789abcdef0123456789abcdef\"").body("again")),
        case("put with a condition that holds", sources(), |name| Req::put(&format!("{name}/plain.txt")).header("if-match", "*").body("again")),
    ]
}

#[test]
fn the_digests_survive_every_method_of_the_object_layer_failing() {
    run(async {
        site().await.all_methods(digest_variants(), &[0]).await;
    });
}

#[test]
fn the_digests_survive_a_failing_call() {
    run(async {
        site().await.all_calls(digest_variants()).await;
    });
}

#[test]
fn the_digests_survive_a_failing_call_when_objects_are_compressed() {
    run(async {
        site_with(Setup { compression: true, ..Setup::full() }).await.all_calls(digest_variants()).await;
    });
}
