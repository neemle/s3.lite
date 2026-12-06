//! The multipart uploads and the part copies in every variant that adds a step to them (a key of the customer, of the server, of
//! the key service; compression; every kind of checksum; the numbers and the headers that are refused), each run once for every
//! storage call that fails in turn, and once for every method of the object layer that fails.
use crate::tests::faults::bucket_failing::{prepare, site, site_with};
use crate::tests::faults::by_method::{Case, Seed, SSEC_KEY, SSEC_MD5, after, case, complete_of, started, upload_of};
use crate::tests::faults::constants::{LIFECYCLE, PARTS, UPLOADS};
use crate::tests::faults::start::Start;
use crate::tests::{Req, Setup, run};

const OTHER_KEY: &str = "QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVowMTIzNDU=";
const OTHER_KEY_MD5: &str = "GAOkzT7rsdElAo2zGgrSgQ==";
const SHA256_OF_PART: &str = "EweZDmulyhRes16ZGCqb7EZTG8VN32VqYCx4D6AkDe4=";
const WRONG_SHA256: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";

type Headers = &'static [(&'static str, &'static str)];

const NONE: Headers = &[];
const SSEC: Headers = &[
    ("x-amz-server-side-encryption-customer-algorithm", "AES256"),
    ("x-amz-server-side-encryption-customer-key", SSEC_KEY),
    ("x-amz-server-side-encryption-customer-key-MD5", SSEC_MD5),
];
const OTHER: Headers = &[
    ("x-amz-server-side-encryption-customer-algorithm", "AES256"),
    ("x-amz-server-side-encryption-customer-key", OTHER_KEY),
    ("x-amz-server-side-encryption-customer-key-MD5", OTHER_KEY_MD5),
];
const SOURCE_SSEC: Headers = &[
    ("x-amz-copy-source-server-side-encryption-customer-algorithm", "AES256"),
    ("x-amz-copy-source-server-side-encryption-customer-key", SSEC_KEY),
    ("x-amz-copy-source-server-side-encryption-customer-key-MD5", SSEC_MD5),
];
const SSE_S3: Headers = &[("x-amz-server-side-encryption", "AES256")];
const KMS: Headers = &[("x-amz-server-side-encryption", "aws:kms"), ("x-amz-server-side-encryption-aws-kms-key-id", "gateway-key")];
const TEXT: Headers = &[("content-type", "text/plain")];
const SHA: Headers = &[("x-amz-checksum-algorithm", "SHA256")];
const CRC: Headers = &[("x-amz-checksum-algorithm", "CRC32C"), ("x-amz-checksum-type", "FULL_OBJECT")];
const COMPOSITE: Headers = &[("x-amz-checksum-algorithm", "CRC32"), ("x-amz-checksum-type", "COMPOSITE")];
const SHA_PART: Headers = &[("x-amz-checksum-sha256", SHA256_OF_PART)];
const WRONG_PART: Headers = &[("x-amz-checksum-sha256", WRONG_SHA256)];
const CRC_PART: Headers = &[("x-amz-checksum-crc32", "2cLpHg==")];
const OTHER_PART: Headers = &[("x-amz-checksum-crc32", "AAAAAA==")];

fn with_headers(mut request: Req, headers: &[(&str, &str)]) -> Req {
    for (name, value) in headers {
        request = request.header(name, value);
    }
    request
}

/// An upload created with the `create` headers and, when `part` is given, holding a first part uploaded with those headers.
fn upload_with(key: &'static str, create: Headers, part: Option<Headers>) -> Seed {
    Box::new(move |gateway, name| {
        Box::pin(async move {
            prepare(gateway, &name, Start::Versioned).await;
            let upload = with_headers(Req::post(&format!("{name}/{key}")).query("uploads", ""), create).send(gateway).await;
            let id = upload.element("UploadId").unwrap_or_default();
            if let Some(headers) = part {
                let sent = with_headers(Req::put(&format!("{name}/{key}")).query("partNumber", "1").query("uploadId", &id), headers).body("some data").send(gateway).await;
                PARTS.lock().insert(name.clone(), sent.header("etag").to_string());
            }
            UPLOADS.lock().insert(name, id);
        })
    })
}

fn part(headers: Headers) -> impl Fn(&str) -> Req + Send + Sync + 'static {
    move |name| with_headers(Req::put(&format!("{name}/big")).query("partNumber", "1").query("uploadId", &upload_of(name)), headers).body("some data")
}

fn complete(headers: Headers) -> impl Fn(&str) -> Req + Send + Sync + 'static {
    move |name| with_headers(Req::post(&format!("{name}/big")).query("uploadId", &upload_of(name)), headers).body(complete_of(name))
}

fn list(headers: Headers) -> impl Fn(&str) -> Req + Send + Sync + 'static {
    move |name| with_headers(Req::get(&format!("{name}/big")).query("uploadId", &upload_of(name)), headers)
}

fn copy_part(key: &'static str, headers: Headers) -> impl Fn(&str) -> Req + Send + Sync + 'static {
    move |name| {
        with_headers(Req::put(&format!("{name}/{key}")).query("partNumber", "1").query("uploadId", &upload_of(name)).header("x-amz-copy-source", &format!("/{name}/obj")), headers)
    }
}

pub(super) fn variant_cases() -> Vec<Case> {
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

const BODY: usize = 10_000;

fn big_body() -> String {
    "the quick brown fox jumps over the lazy dog\n".repeat(BODY / 40)
}

/// A bucket with objects of the kinds a copy reads: plain, with a customer key, a managed key, the key service, a checksum.
fn sources() -> Seed {
    sources_in(Start::Versioned)
}

/// The same in a bucket of another kind.
fn sources_in(start: Start) -> Seed {
    after(
        start,
        vec![
            Box::new(|name| Req::put(&format!("{name}/plain.txt")).body(big_body())),
            Box::new(|name| with_headers(Req::put(&format!("{name}/sealed")), SSEC).body(big_body())),
            Box::new(|name| with_headers(Req::put(&format!("{name}/managed")), SSE_S3).body(big_body())),
            Box::new(|name| with_headers(Req::put(&format!("{name}/kms")), KMS).body(big_body())),
            Box::new(|name| with_headers(Req::put(&format!("{name}/summed")), &[("x-amz-checksum-algorithm", "CRC32C")]).body(big_body())),
            Box::new(|name| Req::put(&format!("{name}/tagged")).header("x-amz-tagging", "a=b").header("x-amz-meta-m", "1").body(big_body())),
        ],
    )
}

/// The sources, and an upload of `big` created with the headers.
fn sources_and_upload(headers: Headers) -> Seed {
    Box::new(move |gateway, name| {
        Box::pin(async move {
            sources()(gateway, name.clone()).await;
            let upload = with_headers(Req::post(&format!("{name}/big")).query("uploads", ""), headers).send(gateway).await;
            UPLOADS.lock().insert(name, upload.element("UploadId").unwrap_or_default());
        })
    })
}

fn copy_of(source: &'static str, target: &'static str, headers: Headers) -> impl Fn(&str) -> Req + Send + Sync + 'static {
    move |name| with_headers(Req::put(&format!("{name}/{target}")).header("x-amz-copy-source", &format!("/{name}/{source}")), headers)
}

const REPLACE: Headers = &[("x-amz-metadata-directive", "REPLACE"), ("x-amz-meta-new", "1"), ("content-type", "text/csv")];
const CLASS: Headers = &[("x-amz-storage-class", "REDUCED_REDUNDANCY"), ("x-amz-metadata-directive", "REPLACE")];
const KMS_CONTEXT: Headers = &[("x-amz-server-side-encryption", "aws:kms"), ("x-amz-server-side-encryption-aws-kms-key-id", "gateway-key"), ("x-amz-server-side-encryption-context", "e30=")];
const TO_SAME: Headers = &[
    ("x-amz-copy-source-server-side-encryption-customer-algorithm", "AES256"),
    ("x-amz-copy-source-server-side-encryption-customer-key", SSEC_KEY),
    ("x-amz-copy-source-server-side-encryption-customer-key-MD5", SSEC_MD5),
    ("x-amz-server-side-encryption-customer-algorithm", "AES256"),
    ("x-amz-server-side-encryption-customer-key", SSEC_KEY),
    ("x-amz-server-side-encryption-customer-key-MD5", SSEC_MD5),
];
const TO_OTHER: Headers = &[
    ("x-amz-copy-source-server-side-encryption-customer-algorithm", "AES256"),
    ("x-amz-copy-source-server-side-encryption-customer-key", SSEC_KEY),
    ("x-amz-copy-source-server-side-encryption-customer-key-MD5", SSEC_MD5),
    ("x-amz-server-side-encryption-customer-algorithm", "AES256"),
    ("x-amz-server-side-encryption-customer-key", OTHER_KEY),
    ("x-amz-server-side-encryption-customer-key-MD5", OTHER_KEY_MD5),
];
const TO_OTHER_REPLACED: Headers = &[
    ("x-amz-metadata-directive", "REPLACE"),
    ("x-amz-meta-new", "1"),
    ("x-amz-copy-source-server-side-encryption-customer-algorithm", "AES256"),
    ("x-amz-copy-source-server-side-encryption-customer-key", SSEC_KEY),
    ("x-amz-copy-source-server-side-encryption-customer-key-MD5", SSEC_MD5),
    ("x-amz-server-side-encryption-customer-algorithm", "AES256"),
    ("x-amz-server-side-encryption-customer-key", OTHER_KEY),
    ("x-amz-server-side-encryption-customer-key-MD5", OTHER_KEY_MD5),
];
const TO_OTHER_SUMMED: Headers = &[
    ("x-amz-copy-source-server-side-encryption-customer-algorithm", "AES256"),
    ("x-amz-copy-source-server-side-encryption-customer-key", SSEC_KEY),
    ("x-amz-copy-source-server-side-encryption-customer-key-MD5", SSEC_MD5),
    ("x-amz-server-side-encryption-customer-algorithm", "AES256"),
    ("x-amz-server-side-encryption-customer-key", OTHER_KEY),
    ("x-amz-server-side-encryption-customer-key-MD5", OTHER_KEY_MD5),
    ("x-amz-checksum-algorithm", "SHA256"),
];
const CHECKSUM_SHA: Headers = &[("x-amz-checksum-algorithm", "SHA256")];
const CHECKSUM_CRC: Headers = &[("x-amz-checksum-algorithm", "CRC32C")];
const TAGS_REPLACED: Headers = &[("x-amz-tagging-directive", "REPLACE"), ("x-amz-tagging", "c=d")];
const TAGS_DROPPED: Headers = &[("x-amz-tagging-directive", "REPLACE")];
const BAD_SOURCE_KEY: Headers = &[
    ("x-amz-copy-source-server-side-encryption-customer-algorithm", "AES256"),
    ("x-amz-copy-source-server-side-encryption-customer-key", OTHER_KEY),
    ("x-amz-copy-source-server-side-encryption-customer-key-MD5", OTHER_KEY_MD5),
];

/// A bucket whose lifecycle rule expires what lives under `a/`, holding one object there.
fn with_lifecycle() -> Seed {
    after(
        Start::Bucket,
        vec![
            Box::new(|name| Req::put(name).query("lifecycle", "").body(LIFECYCLE).with_md5()),
            Box::new(|name| Req::put(&format!("{name}/a/src")).body("source of a copy")),
        ],
    )
}

pub(super) fn copy_variants() -> Vec<Case> {
    vec![
        case("put where a lifecycle rule predicts the expiry", with_lifecycle(), |name| Req::put(&format!("{name}/a/data")).body("written under a rule")),
        case("copy where a lifecycle rule predicts the expiry", with_lifecycle(), |name| Req::put(&format!("{name}/a/copy")).header("x-amz-copy-source", &format!("/{name}/a/src"))),
        case("copy plain text", sources(), copy_of("plain.txt", "copy.txt", NONE)),
        case("copy plain text to a key that is compressed whatever its name", sources(), copy_of("plain.txt", "copy", NONE)),
        case("copy plain text with new metadata", sources(), copy_of("plain.txt", "copy.txt", REPLACE)),
        case("copy plain text onto itself with new metadata", sources(), copy_of("plain.txt", "plain.txt", REPLACE)),
        case("copy plain text onto itself with a new class", sources(), copy_of("plain.txt", "plain.txt", CLASS)),
        case("copy plain text with a class", sources(), copy_of("plain.txt", "copy.txt", CLASS)),
        case("copy plain text into a customer key", sources(), copy_of("plain.txt", "copy.txt", SSEC)),
        case("copy plain text into a managed key", sources(), copy_of("plain.txt", "copy.txt", SSE_S3)),
        case("copy plain text into the key service", sources(), copy_of("plain.txt", "copy.txt", KMS)),
        case("copy plain text into the key service with a context", sources(), copy_of("plain.txt", "copy.txt", KMS_CONTEXT)),
        case("copy plain text with a checksum", sources(), copy_of("plain.txt", "copy.txt", CHECKSUM_SHA)),
        case("copy plain text with a source key it does not need", sources(), copy_of("plain.txt", "copy.txt", BAD_SOURCE_KEY)),
        case("copy a customer key object without the key", sources(), copy_of("sealed", "copy", NONE)),
        case("copy a source key that is too long", sources(), |name| Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/{}", "k".repeat(1100)))),
        case("copy a source that names no object", sources(), |name| Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/"))),
        case("copy a source with a name that is not text", sources(), |name| Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/%ff%fe"))),
        case("copy a customer key object to plain", sources(), copy_of("sealed", "copy", SOURCE_SSEC)),
        case("copy a customer key object with the wrong source key", sources(), copy_of("sealed", "copy", BAD_SOURCE_KEY)),
        case("copy a customer key object to the same key", sources(), copy_of("sealed", "copy", TO_SAME)),
        case("copy a customer key object to another key", sources(), copy_of("sealed", "copy", TO_OTHER)),
        case("rotate the key of an object", sources(), copy_of("sealed", "sealed", TO_OTHER)),
        case("rotate the key of an object and replace its metadata", sources(), copy_of("sealed", "sealed", TO_OTHER_REPLACED)),
        case("rotate the key of an object and ask a checksum", sources(), copy_of("sealed", "sealed", TO_OTHER_SUMMED)),
        case("copy a managed key object", sources(), copy_of("managed", "copy", NONE)),
        case("copy a managed key object to a customer key", sources(), copy_of("managed", "copy", SSEC)),
        case("copy a managed key object onto itself", sources(), copy_of("managed", "managed", REPLACE)),
        case("copy an object of the key service", sources(), copy_of("kms", "copy", NONE)),
        case("copy an object of the key service to the key service", sources(), copy_of("kms", "copy", KMS)),
        case("copy an object that has a checksum", sources(), copy_of("summed", "copy.txt", NONE)),
        case("copy an object that has a checksum with another one", sources(), copy_of("summed", "copy.txt", CHECKSUM_SHA)),
        case("copy an object that has a checksum with the same", sources(), copy_of("summed", "copy.txt", CHECKSUM_CRC)),
        case("copy an object that has tags", sources(), copy_of("tagged", "copy", NONE)),
        case("copy an object that has tags and replace them", sources(), copy_of("tagged", "copy", TAGS_REPLACED)),
        case("copy an object that has tags and drop them", sources(), copy_of("tagged", "copy", TAGS_DROPPED)),
        case("copy an object that has tags onto itself", sources(), copy_of("tagged", "tagged", TAGS_REPLACED)),
        case("copy a version of an object", sources_in(Start::Bucket), |name| Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/plain.txt?versionId=null"))),
        case("copy a version that is not there", sources(), |name| {
            Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/plain.txt?versionId=00000000-0000-0000-0000-000000000000"))
        }),
        case("copy a version that is not an id", sources(), |name| Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/plain.txt?versionId=not-an-id"))),
        case("copy with a source that names no object", sources(), |name| Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/"))),
        case("copy with a source that is encoded", sources(), |name| Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("%2F{name}%2Fplain.txt"))),
        case("copy with the conditions of a source that hold", sources(), |name| {
            Req::put(&format!("{name}/copy"))
                .header("x-amz-copy-source", &format!("/{name}/plain.txt"))
                .header("x-amz-copy-source-if-match", "*")
                .header("x-amz-copy-source-if-unmodified-since", "Wed, 21 Oct 2037 07:28:00 GMT")
        }),
        case("copy with the conditions of a source that do not hold", sources(), |name| {
            Req::put(&format!("{name}/copy"))
                .header("x-amz-copy-source", &format!("/{name}/plain.txt"))
                .header("x-amz-copy-source-if-modified-since", "Wed, 21 Oct 2037 07:28:00 GMT")
        }),
        case("copy with the conditions of the target", sources(), |name| {
            Req::put(&format!("{name}/plain.txt")).header("x-amz-copy-source", &format!("/{name}/tagged")).header("if-none-match", "*")
        }),
        case("copy to a key of a name that is too long", sources(), |name| {
            Req::put(&format!("{name}/{}", "k".repeat(1100))).header("x-amz-copy-source", &format!("/{name}/plain.txt"))
        }),
        case("copy under a lock", sources_in(Start::Locked), |name| {
            Req::put(&format!("{name}/copy"))
                .header("x-amz-copy-source", &format!("/{name}/plain.txt"))
                .header("x-amz-object-lock-mode", "COMPLIANCE")
                .header("x-amz-object-lock-retain-until-date", "2037-01-01T00:00:00.000Z")
                .header("x-amz-object-lock-legal-hold", "ON")
        }),
        case("copy a delete marker", after(Start::Versioned, vec![Box::new(|name| Req::delete(&format!("{name}/obj")))]), copy_of("obj", "copy", NONE)),
    ]
}

#[test]
fn the_copies_survive_every_method_of_the_object_layer_failing() {
    run(async {
        let site = site().await;
        site.all_methods(copy_variants(), &[0]).await;
    });
}

#[test]
fn the_copies_survive_a_failing_call() {
    run(async {
        site().await.all_calls(copy_variants()).await;
    });
}

#[test]
fn the_copies_survive_a_failing_call_when_objects_are_compressed() {
    run(async {
        let site = site_with(Setup { compression: true, ..Setup::full() }).await;
        site.all_calls(copy_variants()).await;
        site.all_methods(copy_variants(), &[0]).await;
    });
}

#[test]
fn the_copies_survive_a_failing_call_without_a_key_service_and_without_tls() {
    run(async {
        site_with(Setup { kms: false, tls: false, ..Setup::full() }).await.all_calls(copy_variants()).await;
    });
}

const SELECT_ALL: &str = "<SelectObjectContentRequest><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><CSV><FileHeaderInfo>NONE</FileHeaderInfo></CSV></InputSerialization><OutputSerialization><CSV/></OutputSerialization></SelectObjectContentRequest>";
const SELECT_BAD_SQL: &str = "<SelectObjectContentRequest><Expression>select from where</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><CSV/></InputSerialization><OutputSerialization><CSV/></OutputSerialization></SelectObjectContentRequest>";
const SELECT_NO_INPUT: &str = "<SelectObjectContentRequest><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType><OutputSerialization><CSV/></OutputSerialization></SelectObjectContentRequest>";
const SELECT_JSON: &str = "<SelectObjectContentRequest><Expression>select s.a from s3object s</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><JSON><Type>LINES</Type></JSON></InputSerialization><OutputSerialization><JSON/></OutputSerialization><RequestProgress><Enabled>true</Enabled></RequestProgress></SelectObjectContentRequest>";
const SELECT_BAD_JSON: &str = "<SelectObjectContentRequest><Expression>select s.a from s3object s</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><JSON><Type>LINES</Type></JSON></InputSerialization><OutputSerialization><CSV/></OutputSerialization></SelectObjectContentRequest>";
const SELECT_GZIP: &str = "<SelectObjectContentRequest><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><CompressionType>GZIP</CompressionType><CSV/></InputSerialization><OutputSerialization><CSV/></OutputSerialization></SelectObjectContentRequest>";
const SELECT_PARQUET: &str = "<SelectObjectContentRequest><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><Parquet/></InputSerialization><OutputSerialization><JSON/></OutputSerialization></SelectObjectContentRequest>";

fn select_on(key: &'static str, document: &'static str, headers: Headers) -> impl Fn(&str) -> Req + Send + Sync + 'static {
    move |name| with_headers(Req::post(&format!("{name}/{key}")).query("select", "").query("select-type", "2"), headers).body(document)
}

pub(super) fn select_variants() -> Vec<Case> {
    let json = after(Start::Versioned, vec![Box::new(|name| Req::put(&format!("{name}/data.json")).body("{\"a\":1}\n{\"a\":2}\n"))]);
    let json_again = after(Start::Versioned, vec![Box::new(|name| Req::put(&format!("{name}/data.json")).body("{\"a\":1}\n{\"a\":2}\n"))]);
    vec![
        case("select over text", sources(), select_on("plain.txt", SELECT_ALL, NONE)),
        case("select over text with a bad expression", sources(), select_on("plain.txt", SELECT_BAD_SQL, NONE)),
        case("select over text without an input", sources(), select_on("plain.txt", SELECT_NO_INPUT, NONE)),
        case("select over text said to be zipped", sources(), select_on("plain.txt", SELECT_GZIP, NONE)),
        case("select over text said to be a table", sources(), select_on("plain.txt", SELECT_PARQUET, NONE)),
        case("select over text with a range", sources(), select_on("plain.txt", SELECT_ALL, &[("range", "bytes=1-5")])),
        case("select over a customer key object", sources(), select_on("sealed", SELECT_ALL, SSEC)),
        case("select over a customer key object without the key", sources(), select_on("sealed", SELECT_ALL, NONE)),
        case("select over a managed key object", sources(), select_on("managed", SELECT_ALL, NONE)),
        case("select over an object that is not there", sources(), select_on("absent", SELECT_ALL, NONE)),
        case("select over lines of json", json, select_on("data.json", SELECT_JSON, NONE)),
        case("select over lines of json with another output", json_again, select_on("data.json", SELECT_BAD_JSON, NONE)),
        case("select over a multipart object", finished_upload("big.csv", NONE, NONE), select_on("big.csv", SELECT_ALL, NONE)),
        case("select over a compressed multipart object", finished_upload("big.txt", TEXT, TEXT), select_on("big.txt", SELECT_ALL, NONE)),
        case("select over a customer key multipart object", finished_upload("big.csv", SSEC, SSEC), select_on("big.csv", SELECT_ALL, SSEC)),
    ]
}

#[test]
fn the_selects_survive_every_method_of_the_object_layer_failing() {
    run(async {
        site().await.all_methods(select_variants(), &[0]).await;
    });
}

#[test]
fn the_selects_survive_a_failing_call() {
    run(async {
        site().await.all_calls(select_variants()).await;
    });
}

#[test]
fn the_selects_survive_a_failing_call_when_objects_are_compressed() {
    run(async {
        site_with(Setup { compression: true, ..Setup::full() }).await.all_calls(select_variants()).await;
    });
}

/// A finished upload of `big` (text of five thousand bytes in one part) created with the `create` headers, whose
/// parts are sent with the `part` headers.
fn finished_upload(key: &'static str, create: Headers, part: Headers) -> Seed {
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

pub(super) fn read_variants() -> Vec<Case> {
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

const REPLICA: Headers = &[
    ("X-S3lite-Source-Replication-Request", "true"),
    ("X-Amz-Bucket-Replication-Status", "REPLICA"),
    ("X-S3lite-Source-Mtime", "2020-01-02T03:04:05.000000006Z"),
    ("X-S3lite-Source-Etag", "5eb63bbbe01eeed093cb22bb8f5acdc3"),
];
const REPLICA_TAGGED: Headers = &[
    ("X-S3lite-Source-Replication-Request", "true"),
    ("X-Amz-Bucket-Replication-Status", "REPLICA"),
    ("X-S3lite-Source-Replication-Tagging-Timestamp", "2031-01-02T03:04:05.000000006Z"),
    ("x-amz-tagging", "a=b"),
];
const REPLICA_LOCKED: Headers = &[
    ("X-S3lite-Source-Replication-Request", "true"),
    ("X-Amz-Bucket-Replication-Status", "REPLICA"),
    ("x-amz-object-lock-mode", "GOVERNANCE"),
    ("x-amz-object-lock-retain-until-date", "2037-01-01T00:00:00.000Z"),
    ("x-amz-object-lock-legal-hold", "ON"),
    ("X-S3lite-Source-Replication-Retention-Timestamp", "2031-01-02T03:04:05.000000006Z"),
    ("X-S3lite-Source-Replication-LegalHold-Timestamp", "2031-01-02T03:04:05.000000006Z"),
];
const REPLICA_MARKER: Headers = &[
    ("X-S3lite-Source-Replication-Request", "true"),
    ("X-S3lite-Source-DeleteMarker", "true"),
    ("X-S3lite-Source-Mtime", "2022-01-02T03:04:05.000000006Z"),
];
const REPLICA_CHECK: Headers = &[("X-S3lite-Source-Replication-Check", "true")];
const REPLICA_PROXY: Headers = &[("X-S3lite-Source-Proxy-Request", "true")];
const MARKER_ONLY: Headers = &[("X-S3lite-Source-Replication-Request", "yes")];

pub(super) fn replica_variants() -> Vec<Case> {
    let mut sealed = Vec::from(SSEC);
    sealed.extend_from_slice(REPLICA);
    let sealed: Headers = Box::leak(sealed.into_boxed_slice());
    vec![
        case("put as a replica", sources(), |name| with_headers(Req::put(&format!("{name}/plain.txt")), REPLICA).body("replicated")),
        case("put as a replica over an object with the same tag", sources(), |name| {
            with_headers(Req::put(&format!("{name}/plain.txt")), &[("X-S3lite-Source-Replication-Request", "true"), ("X-Amz-Bucket-Replication-Status", "REPLICA"), ("X-S3lite-Source-Etag", "5eb63bbbe01eeed093cb22bb8f5acdc3")]).body("replicated")
        }),
        case("put as a replica with tags", sources(), |name| with_headers(Req::put(&format!("{name}/tagged")), REPLICA_TAGGED).body("replicated")),
        case("put as a replica under a lock", sources_in(Start::Locked), |name| with_headers(Req::put(&format!("{name}/new")), REPLICA_LOCKED).body("replicated")),
        case("put as a replica with a customer key", sources(), move |name| with_headers(Req::put(&format!("{name}/sealed")), sealed).body("replicated")),
        case("put as a replica with a customer key under a condition", sources(), move |name| with_headers(Req::put(&format!("{name}/sealed")), sealed).header("if-match", "*").body("replicated")),
        case("put as a replica with a customer key under a condition that cannot hold", sources(), move |name| with_headers(Req::put(&format!("{name}/sealed")), sealed).header("if-none-match", "*").body("replicated")),
        case("put as a replica over a delete marker", with_marker(), |name| with_headers(Req::put(&format!("{name}/obj")), REPLICA).body("replicated")),
        case("put as a replica of a managed key", sources(), |name| with_headers(Req::put(&format!("{name}/managed")), &[("X-S3lite-Source-Replication-Request", "true"), ("X-Amz-Bucket-Replication-Status", "REPLICA"), ("x-amz-server-side-encryption", "AES256")]).body("replicated")),
        case("put with the marker of a replica only", sources(), |name| with_headers(Req::put(&format!("{name}/other")), MARKER_ONLY).body("x")),
        case("put with a probe of the replication settings", sources(), |name| with_headers(Req::put(&format!("{name}/probe")), REPLICA_CHECK).body("x")),
        case("put with a proxy request", sources(), |name| with_headers(Req::put(&format!("{name}/proxy")), REPLICA_PROXY).body("x")),
        case("delete as a replica", sources(), |name| with_headers(Req::delete(&format!("{name}/plain.txt")), REPLICA_MARKER)),
        case("delete a marker as a replica", sources(), |name| {
            with_headers(Req::delete(&format!("{name}/plain.txt")), &[("X-S3lite-Source-Replication-Request", "true"), ("X-S3lite-Source-DeleteMarker", "true"), ("X-S3lite-Source-DeleteMarker-Delete", "true")])
        }),
        case("delete with a probe of the replication settings", sources(), |name| with_headers(Req::delete(&format!("{name}/plain.txt")), REPLICA_CHECK)),
        case("copy as a replica", sources(), |name| {
            with_headers(Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/plain.txt")), REPLICA)
        }),
        case("copy a customer key object as a replica", sources(), |name| {
            with_headers(Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/sealed")), REPLICA)
        }),
        case("create an upload as a replica", sources(), |name| with_headers(Req::post(&format!("{name}/big")).query("uploads", ""), REPLICA)),
        case("create an upload as a replica with tags", sources(), |name| with_headers(Req::post(&format!("{name}/big")).query("uploads", ""), REPLICA_TAGGED)),
        case("create an upload as a replica under a lock", sources_in(Start::Locked), |name| with_headers(Req::post(&format!("{name}/big")).query("uploads", ""), REPLICA_LOCKED)),
        case("create an upload with a probe", sources(), |name| with_headers(Req::post(&format!("{name}/big")).query("uploads", ""), REPLICA_CHECK)),
        case("part of an upload of a replica", replica_upload(), |name| {
            with_headers(Req::put(&format!("{name}/big")).query("partNumber", "1").query("uploadId", &upload_of(name)), REPLICA).body("some data")
        }),
        case("complete the upload of a replica", replica_upload_with_part(), |name| {
            with_headers(Req::post(&format!("{name}/big")).query("uploadId", &upload_of(name)), REPLICA).body(complete_of(name))
        }),
        case("part of an upload of a replica with a customer key", replica_sealed_upload(), move |name| {
            with_headers(Req::put(&format!("{name}/big")).query("partNumber", "1").query("uploadId", &upload_of(name)), sealed).body("some data")
        }),
        case("tag as a replica", sources(), |name| with_headers(Req::put(&format!("{name}/plain.txt")).query("tagging", "").body(TAGS_DOCUMENT), REPLICA_TAGGED)),
        case("delete the tags as a replica", sources(), |name| with_headers(Req::delete(&format!("{name}/tagged")).query("tagging", ""), REPLICA_TAGGED)),
        case("retain as a replica", sources_in(Start::Locked), |name| {
            with_headers(Req::put(&format!("{name}/obj")).query("retention", "").body(RETENTION_DOCUMENT).with_md5(), REPLICA_LOCKED)
        }),
        case("hold as a replica", sources_in(Start::Locked), |name| {
            with_headers(Req::put(&format!("{name}/obj")).query("legal-hold", "").body(HOLD_DOCUMENT).with_md5(), REPLICA_LOCKED)
        }),
        case("read as a replica", sources(), |name| with_headers(Req::get(&format!("{name}/plain.txt")), REPLICA_PROXY)),
        case("read a customer key object as a replica", sources(), |name| with_headers(Req::get(&format!("{name}/sealed")), REPLICA)),
        case("head a customer key object as a replica", sources(), |name| with_headers(Req::head(&format!("{name}/sealed")), REPLICA)),
        case("read attributes of a customer key object as a replica", sources(), |name| {
            with_headers(Req::get(&format!("{name}/sealed")).query("attributes", "").header("x-amz-object-attributes", "ETag,ObjectSize"), REPLICA)
        }),
        case("head a version as a replica", sources(), |name| with_headers(Req::head(&format!("{name}/plain.txt")).query("versionId", "null"), REPLICA)),
        case("head a delete marker as a replica", after(Start::Versioned, vec![Box::new(|name| Req::delete(&format!("{name}/obj")))]), |name| {
            with_headers(Req::head(&format!("{name}/obj")), REPLICA)
        }),
    ]
}

const TAGS_DOCUMENT: &str = "<Tagging><TagSet><Tag><Key>k</Key><Value>v</Value></Tag></TagSet></Tagging>";
const RETENTION_DOCUMENT: &str = "<Retention><Mode>GOVERNANCE</Mode><RetainUntilDate>2037-01-01T00:00:00.000Z</RetainUntilDate></Retention>";
const HOLD_DOCUMENT: &str = "<LegalHold><Status>ON</Status></LegalHold>";

fn replica_upload() -> Seed {
    upload_with("big", REPLICA, None)
}

fn replica_upload_with_part() -> Seed {
    upload_with("big", REPLICA, Some(REPLICA))
}

fn replica_sealed_upload() -> Seed {
    let mut headers = Vec::from(SSEC);
    headers.extend_from_slice(REPLICA);
    let headers: Headers = Box::leak(headers.into_boxed_slice());
    upload_with("big", headers, None)
}

#[test]
fn the_replicas_survive_every_method_of_the_object_layer_failing() {
    run(async {
        site().await.all_methods(replica_variants(), &[0]).await;
    });
}

#[test]
fn the_replicas_survive_a_failing_call() {
    run(async {
        site().await.all_calls(replica_variants()).await;
    });
}

#[test]
fn the_replicas_survive_a_failing_call_when_objects_are_compressed() {
    run(async {
        site_with(Setup { compression: true, ..Setup::full() }).await.all_calls(replica_variants()).await;
    });
}

const SUSPENDED: &str = "<VersioningConfiguration><Status>Suspended</Status></VersioningConfiguration>";

/// A bucket whose versioning was suspended after it held objects: they have versions of their own and a null one.
fn suspended() -> Seed {
    after(
        Start::Versioned,
        vec![
            Box::new(|name| Req::put(name).query("versioning", "").body(SUSPENDED)),
            Box::new(|name| Req::put(&format!("{name}/null-version")).body("written while suspended")),
            Box::new(|name| Req::put(&format!("{name}/dir/")).body("")),
        ],
    )
}

/// A versioned bucket that holds a delete marker over an object, and a directory object.
fn with_marker() -> Seed {
    after(
        Start::Versioned,
        vec![Box::new(|name| Req::delete(&format!("{name}/obj"))), Box::new(|name| Req::put(&format!("{name}/dir/")).body(""))],
    )
}

pub(super) fn delete_variants() -> Vec<Case> {
    const MANY_WITH_DIRECTORY: &str = "<Delete><Object><Key>dir/</Key></Object><Object><Key>obj</Key></Object><Object><Key>null-version</Key><VersionId>null</VersionId></Object><Object><Key>other</Key><VersionId>not-an-id</VersionId></Object><Object><Key>other</Key><VersionId>00000000-0000-0000-0000-000000000000</VersionId></Object></Delete>";
    const EMPTY: &str = "<Delete></Delete>";
    const DIRECTORY_VERSION: &str = "<Delete><Object><Key>dir/</Key><VersionId>null</VersionId></Object><Object><Key>dir/</Key><VersionId>00000000-0000-0000-0000-000000000000</VersionId></Object></Delete>";
    let many = |document: &'static str| move |name: &str| Req::post(name).query("delete", "").body(document).with_md5();
    vec![
        case("delete when versioning is suspended", suspended(), |name| Req::delete(&format!("{name}/null-version"))),
        case("delete a directory object when versioning is suspended", suspended(), |name| Req::delete(&format!("{name}/dir/"))),
        case("delete a version when versioning is suspended", suspended(), |name| Req::delete(&format!("{name}/obj")).query("versionId", "null")),
        case("delete many when versioning is suspended", suspended(), many(MANY_WITH_DIRECTORY)),
        case("delete a delete marker", with_marker(), |name| Req::delete(&format!("{name}/obj"))),
        case("delete over a delete marker with a condition", with_marker(), |name| Req::delete(&format!("{name}/obj")).header("if-match", "*")),
        case("delete with a condition that cannot hold", sources(), |name| Req::delete(&format!("{name}/plain.txt")).header("if-match", "\"0123456789abcdef0123456789abcdef\"")),
        case("delete with a condition that holds", sources(), |name| Req::delete(&format!("{name}/plain.txt")).header("if-match", "*")),
        case("delete a customer key object with a condition", sources(), |name| Req::delete(&format!("{name}/sealed")).header("if-match", "\"0123456789abcdef0123456789abcdef\"")),
        case("delete a key that is not an object", sources(), |name| Req::delete(&format!("{name}/absent/"))),
        case("delete a version that is not an id", sources(), |name| Req::delete(&format!("{name}/plain.txt")).query("versionId", "not-an-id")),
        case("delete with a force header", sources(), |name| Req::delete(&format!("{name}/prefix/")).header("x-s3lite-force-delete", "true")),
        case("delete with a force header on a locked bucket", sources_in(Start::Locked), |name| Req::delete(&format!("{name}/prefix/")).header("x-s3lite-force-delete", "true")),
        case("delete with a force header that is not a switch", sources(), |name| Req::delete(&format!("{name}/prefix/")).header("x-s3lite-force-delete", "maybe")),
        case("delete a locked object", sources_in(Start::Locked), |name| Req::delete(&format!("{name}/obj"))),
        case("delete a locked version", sources_in(Start::Locked), |name| Req::delete(&format!("{name}/obj")).query("versionId", "null")),
        case("delete with a mode of the bypass that is not valid", sources_in(Start::Locked), |name| Req::delete(&format!("{name}/obj")).header("x-amz-bypass-governance-retention", "sometimes")),
        case("delete many with directories", with_marker(), many(MANY_WITH_DIRECTORY)),
        case("delete many directory versions", with_marker(), many(DIRECTORY_VERSION)),
        case("delete many without objects", sources(), many(EMPTY)),
        case("delete many with a document that is not valid", sources(), many("<Delete><Object>")),
        case("delete many with more objects than allowed", sources(), |name| {
            let objects = (0..1001).map(|index| format!("<Object><Key>k{index}</Key></Object>")).collect::<String>();
            Req::post(name).query("delete", "").body(format!("<Delete>{objects}</Delete>")).with_md5()
        }),
        case("delete many over markers", with_marker(), many("<Delete><Object><Key>obj</Key></Object><Object><Key>other</Key></Object></Delete>")),
        case("delete many from a locked bucket", sources_in(Start::Locked), many("<Delete><Object><Key>obj</Key></Object><Object><Key>obj</Key><VersionId>null</VersionId></Object></Delete>")),
        case("delete many from a locked bucket with the bypass", sources_in(Start::Locked), |name| {
            Req::post(name).query("delete", "").header("x-amz-bypass-governance-retention", "true").body("<Delete><Object><Key>obj</Key><VersionId>null</VersionId></Object></Delete>").with_md5()
        }),
        case("delete many from a bucket that is not there", started(Start::Nothing), many("<Delete><Object><Key>obj</Key></Object></Delete>")),
        case("delete many as a replica", sources(), |name| {
            with_headers(Req::post(name).query("delete", ""), REPLICA).body("<Delete><Object><Key>plain.txt</Key></Object></Delete>").with_md5()
        }),
    ]
}

pub(super) fn list_variants() -> Vec<Case> {
    let list = |headers: &'static [(&'static str, &'static str)]| {
        move |name: &str| {
            let mut request = Req::get(name);
            for (query, value) in headers {
                request = request.query(query, value);
            }
            request
        }
    };
    vec![
        case("list a prefix that is not valid", sources(), list(&[("prefix", "a//b")])),
        case("list a prefix of dots", sources(), list(&[("prefix", "../..")])),
        case("list a prefix of a control character", sources(), list(&[("prefix", "a\u{1}b")])),
        case("list v1 with a marker", sources(), list(&[("marker", "managed"), ("max-keys", "2"), ("delimiter", "/")])),
        case("list v1 with an encoding", sources(), list(&[("encoding-type", "url"), ("prefix", "p"), ("delimiter", "l")])),
        case("list v1 with an encoding that is not known", sources(), list(&[("encoding-type", "base64")])),
        case("list v1 with no keys", sources(), list(&[("max-keys", "0")])),
        case("list v1 with a number of keys that is not valid", sources(), list(&[("max-keys", "-1")])),
        case("list v1 with a number of keys that is too large", sources(), list(&[("max-keys", "100000")])),
        case("list v1 with a number of keys that is not a number", sources(), list(&[("max-keys", "many")])),
        case("list v2 with a token", sources(), list(&[("list-type", "2"), ("max-keys", "1"), ("continuation-token", "not-a-token")])),
        case("list v2 from a key", sources(), list(&[("list-type", "2"), ("start-after", "k"), ("fetch-owner", "true")])),
        case("list the versions of objects that were written without versioning", sources_in(Start::Bucket), list(&[("versions", ""), ("max-keys", "2")])),
        case("list the versions of objects that were written without versioning from a key", sources_in(Start::Bucket), list(&[("versions", ""), ("key-marker", "a"), ("version-id-marker", "null"), ("max-keys", "3")])),
        case("list v2 of a type that is not known", sources(), list(&[("list-type", "3")])),
        case("list v2 with an encoding", sources(), list(&[("list-type", "2"), ("encoding-type", "url"), ("delimiter", "/"), ("prefix", "s")])),
        case("list v2 of encrypted objects", sources(), list(&[("list-type", "2"), ("prefix", "sealed")])),
        case("list v2 of objects of the key service", sources(), list(&[("list-type", "2"), ("prefix", "kms")])),
        case("list versions with markers", sources(), list(&[("versions", ""), ("key-marker", "managed"), ("version-id-marker", "00000000-0000-0000-0000-000000000000")])),
        case("list versions with a marker that is not an id", sources(), list(&[("versions", ""), ("key-marker", "managed"), ("version-id-marker", "not-an-id")])),
        case("list versions with an id of a marker and no key", sources(), list(&[("versions", ""), ("version-id-marker", "null")])),
        case("list versions with a delimiter", sources(), list(&[("versions", ""), ("delimiter", "e"), ("encoding-type", "url")])),
        case("list versions over markers", with_marker(), list(&[("versions", "")])),
        case("list versions of objects written while suspended", suspended(), list(&[("versions", "")])),
        case("list versions of encrypted objects", sources(), list(&[("versions", ""), ("prefix", "sealed")])),
        case("list uploads with markers", upload_with("big", NONE, Some(NONE)), list(&[("uploads", ""), ("key-marker", "a"), ("upload-id-marker", "b"), ("delimiter", "/"), ("encoding-type", "url")])),
        case("list uploads with a prefix and a delimiter", upload_with("a/big", NONE, Some(NONE)), list(&[("uploads", ""), ("prefix", "a"), ("delimiter", "/")])),
        case("list uploads of an encrypted upload", upload_with("big", SSE_S3, Some(NONE)), list(&[("uploads", "")])),
        case("list uploads of a customer key upload", upload_with("big", SSEC, Some(SSEC)), list(&[("uploads", "")])),
        case("list parts after a part", upload_with("big", NONE, Some(NONE)), |name| Req::get(&format!("{name}/big")).query("uploadId", &upload_of(name)).query("part-number-marker", "1").query("max-parts", "5").query("encoding-type", "url")),
        case("list parts with a number that is not valid", upload_with("big", NONE, Some(NONE)), |name| Req::get(&format!("{name}/big")).query("uploadId", &upload_of(name)).query("max-parts", "-3")),
        case("list the parts of an encrypted upload", upload_with("big", SSE_S3, Some(NONE)), |name| Req::get(&format!("{name}/big")).query("uploadId", &upload_of(name))),
        case("list the parts of an upload that is not there", started(Start::Bucket), |name| Req::get(&format!("{name}/big")).query("uploadId", "nosuchupload")),
        case("list the buckets", started(Start::Bucket), |_| Req::get("")),
        case("list the buckets with a prefix", started(Start::Bucket), |_| Req::get("").query("prefix", "a").query("max-buckets", "1").query("continuation-token", "a")),
        case("list the buckets with a number that is not valid", started(Start::Bucket), |_| Req::get("").query("max-buckets", "-1")),
    ]
}

#[test]
fn the_deletes_and_the_lists_survive_every_method_of_the_object_layer_failing() {
    run(async {
        let site = site().await;
        site.all_methods(delete_variants(), &[0]).await;
        site.all_methods(list_variants(), &[0]).await;
    });
}

#[test]
fn the_deletes_and_the_lists_survive_a_failing_call() {
    run(async {
        let site = site().await;
        site.all_calls(delete_variants()).await;
        site.all_calls(list_variants()).await;
    });
}

#[test]
fn the_deletes_and_the_lists_survive_a_failing_call_when_objects_are_compressed() {
    run(async {
        let site = site_with(Setup { compression: true, ..Setup::full() }).await;
        site.all_calls(delete_variants()).await;
        site.all_calls(list_variants()).await;
    });
}

const WRONG_HEX: &str = "0000000000000000000000000000000000000000000000000000000000000000";

pub(super) fn digest_variants() -> Vec<Case> {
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

/// The requests that name a version, with a name that is no version.
pub(super) fn version_variants() -> Vec<Case> {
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

pub(super) fn creation_variants() -> Vec<Case> {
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
pub(super) fn odd_variants() -> Vec<Case> {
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
