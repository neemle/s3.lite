use super::*;

const BODY: usize = 10_000;

fn big_body() -> String {
    "the quick brown fox jumps over the lazy dog\n".repeat(BODY / 40)
}

/// A bucket with objects of the kinds a copy reads: plain, with a customer key, a managed key, the key service, a checksum.
pub(crate) fn sources() -> Seed {
    sources_in(Start::Versioned)
}

/// The same in a bucket of another kind.
pub(crate) fn sources_in(start: Start) -> Seed {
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
pub(crate) fn sources_and_upload(headers: Headers) -> Seed {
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

pub(crate) fn copy_variants() -> Vec<Case> {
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
