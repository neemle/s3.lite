//! The multipart uploads and the part copies in every variant that adds a step to them (a key of the customer, of the server, of
//! the key service; compression; every kind of checksum; the numbers and the headers that are refused), each run once for every
//! storage call that fails in turn, and once for every method of the object layer that fails.
use crate::tests::faults::bucket_failing::{prepare, site, site_with};
use crate::tests::faults::by_method::{Case, Seed, SSEC_KEY, SSEC_MD5, after, case, complete_of, started, upload_of};
use crate::tests::faults::constants::{PARTS, UPLOADS};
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

pub(super) fn copy_variants() -> Vec<Case> {
    vec![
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
    ("X-Minio-Source-Replication-Request", "true"),
    ("X-Amz-Bucket-Replication-Status", "REPLICA"),
    ("X-Minio-Source-Mtime", "2020-01-02T03:04:05.000000006Z"),
    ("X-Minio-Source-Etag", "5eb63bbbe01eeed093cb22bb8f5acdc3"),
];
const REPLICA_TAGGED: Headers = &[
    ("X-Minio-Source-Replication-Request", "true"),
    ("X-Amz-Bucket-Replication-Status", "REPLICA"),
    ("X-Minio-Source-Replication-Tagging-Timestamp", "2031-01-02T03:04:05.000000006Z"),
    ("x-amz-tagging", "a=b"),
];
const REPLICA_LOCKED: Headers = &[
    ("X-Minio-Source-Replication-Request", "true"),
    ("X-Amz-Bucket-Replication-Status", "REPLICA"),
    ("x-amz-object-lock-mode", "GOVERNANCE"),
    ("x-amz-object-lock-retain-until-date", "2037-01-01T00:00:00.000Z"),
    ("x-amz-object-lock-legal-hold", "ON"),
    ("X-Minio-Source-Replication-Retention-Timestamp", "2031-01-02T03:04:05.000000006Z"),
    ("X-Minio-Source-Replication-LegalHold-Timestamp", "2031-01-02T03:04:05.000000006Z"),
];
const REPLICA_MARKER: Headers = &[
    ("X-Minio-Source-Replication-Request", "true"),
    ("X-Minio-Source-DeleteMarker", "true"),
    ("X-Minio-Source-Mtime", "2022-01-02T03:04:05.000000006Z"),
];
const REPLICA_CHECK: Headers = &[("X-Minio-Source-Replication-Check", "true")];
const REPLICA_PROXY: Headers = &[("X-Minio-Source-Proxy-Request", "true")];
const MARKER_ONLY: Headers = &[("X-Minio-Source-Replication-Request", "yes")];

pub(super) fn replica_variants() -> Vec<Case> {
    let mut sealed = Vec::from(SSEC);
    sealed.extend_from_slice(REPLICA);
    let sealed: Headers = Box::leak(sealed.into_boxed_slice());
    vec![
        case("put as a replica", sources(), |name| with_headers(Req::put(&format!("{name}/plain.txt")), REPLICA).body("replicated")),
        case("put as a replica over an object with the same tag", sources(), |name| {
            with_headers(Req::put(&format!("{name}/plain.txt")), &[("X-Minio-Source-Replication-Request", "true"), ("X-Amz-Bucket-Replication-Status", "REPLICA"), ("X-Minio-Source-Etag", "5eb63bbbe01eeed093cb22bb8f5acdc3")]).body("replicated")
        }),
        case("put as a replica with tags", sources(), |name| with_headers(Req::put(&format!("{name}/tagged")), REPLICA_TAGGED).body("replicated")),
        case("put as a replica under a lock", sources_in(Start::Locked), |name| with_headers(Req::put(&format!("{name}/new")), REPLICA_LOCKED).body("replicated")),
        case("put as a replica with a customer key", sources(), move |name| with_headers(Req::put(&format!("{name}/sealed")), sealed).body("replicated")),
        case("put as a replica of a managed key", sources(), |name| with_headers(Req::put(&format!("{name}/managed")), &[("X-Minio-Source-Replication-Request", "true"), ("X-Amz-Bucket-Replication-Status", "REPLICA"), ("x-amz-server-side-encryption", "AES256")]).body("replicated")),
        case("put with the marker of a replica only", sources(), |name| with_headers(Req::put(&format!("{name}/other")), MARKER_ONLY).body("x")),
        case("put with a probe of the replication settings", sources(), |name| with_headers(Req::put(&format!("{name}/probe")), REPLICA_CHECK).body("x")),
        case("put with a proxy request", sources(), |name| with_headers(Req::put(&format!("{name}/proxy")), REPLICA_PROXY).body("x")),
        case("delete as a replica", sources(), |name| with_headers(Req::delete(&format!("{name}/plain.txt")), REPLICA_MARKER)),
        case("delete a marker as a replica", sources(), |name| {
            with_headers(Req::delete(&format!("{name}/plain.txt")), &[("X-Minio-Source-Replication-Request", "true"), ("X-Minio-Source-DeleteMarker", "true"), ("X-Minio-Source-DeleteMarker-Delete", "true")])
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
