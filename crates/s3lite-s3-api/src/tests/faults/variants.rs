//! The writes of the S3 layer with every kind of request header that adds a step to them (encryption of each kind, checksums,
//! storage class, tags, conditions, retention): each variant is run once per storage call it makes, with that call failing, so
//! that the error half of every step is met. Whatever call fails, the reply is a whole S3 reply.
use crate::tests::faults::bucket_failing::{prepare, site};
use crate::tests::faults::constants::UPLOADS;
use crate::tests::faults::start::Start;
use crate::tests::{Gateway, Req, run};
use futures::future::BoxFuture;

const SSEC_KEY: &str = "MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=";
const SSEC_MD5: &str = "hRasmdxgYDKV3nvbahU1MA==";
const SHA256_OF_BODY: &str = "LPJNul+wow4m6DsqxbninhsWHlwfp0JecwQzYpOLmCQ=";

type Headers = &'static [(&'static str, &'static str)];

/// The headers of each kind of write.
const VARIANTS: &[(&str, Headers)] = &[
    ("plain", &[]),
    ("customer key", &[("x-amz-server-side-encryption-customer-algorithm", "AES256"), ("x-amz-server-side-encryption-customer-key", SSEC_KEY), ("x-amz-server-side-encryption-customer-key-MD5", SSEC_MD5)]),
    ("customer key with a wrong digest", &[("x-amz-server-side-encryption-customer-algorithm", "AES256"), ("x-amz-server-side-encryption-customer-key", SSEC_KEY), ("x-amz-server-side-encryption-customer-key-MD5", "AAAAAAAAAAAAAAAAAAAAAA==")]),
    ("managed key", &[("x-amz-server-side-encryption", "AES256")]),
    ("kms key", &[("x-amz-server-side-encryption", "aws:kms"), ("x-amz-server-side-encryption-aws-kms-key-id", "test-key")]),
    ("kms key with a context", &[("x-amz-server-side-encryption", "aws:kms"), ("x-amz-server-side-encryption-context", "e30=")]),
    ("checksum", &[("x-amz-checksum-sha256", SHA256_OF_BODY)]),
    ("checksum algorithm", &[("x-amz-sdk-checksum-algorithm", "CRC32C")]),
    ("wrong checksum", &[("x-amz-checksum-sha256", "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=")]),
    ("storage class", &[("x-amz-storage-class", "REDUCED_REDUNDANCY")]),
    ("tags", &[("x-amz-tagging", "a=b&c=d")]),
    ("metadata", &[("x-amz-meta-one", "1"), ("content-type", "text/plain"), ("content-encoding", "gzip"), ("cache-control", "no-cache")]),
    ("redirect", &[("x-amz-website-redirect-location", "/elsewhere")]),
    ("condition", &[("if-none-match", "*")]),
    ("unmet condition", &[("if-match", "\"nope\"")]),
    ("retention", &[("x-amz-object-lock-mode", "GOVERNANCE"), ("x-amz-object-lock-retain-until-date", "2037-01-01T00:00:00.000Z"), ("x-amz-object-lock-legal-hold", "ON")]),
    ("decoded length", &[("x-amz-decoded-content-length", "9"), ("content-encoding", "aws-chunked")]),
];

fn with_headers(mut request: Req, headers: Headers) -> Req {
    for (name, value) in headers {
        request = request.header(name, value);
    }
    request
}

#[test]
fn a_write_with_any_kind_of_header_survives_a_failing_storage_call() {
    run(async {
        let site = site().await;
        for cold in [false, true] {
            site.cold.set(cold);
            for (label, headers) in VARIANTS {
                for start in [Start::Bucket, Start::Locked] {
                    site.sweep(&format!("put with {label}"), start, |name| with_headers(Req::put(&format!("{name}/obj")), headers).body("some data")).await;
                }
                let upload = site.sweep(&format!("create upload with {label}"), Start::Bucket, |name| with_headers(Req::post(&format!("{name}/big")).query("uploads", ""), headers)).await;
                let _ = upload;
            }
        }
    });
}

#[test]
fn a_copy_or_a_part_with_any_kind_of_header_survives_a_failing_storage_call() {
    run(async {
        let site = site().await;
        let seeded = move |gateway: &'static Gateway, name: String| -> BoxFuture<'static, ()> { Box::pin(async move { prepare(gateway, &name, Start::Versioned).await }) };
        let started = move |gateway: &'static Gateway, name: String| -> BoxFuture<'static, ()> {
            Box::pin(async move {
                prepare(gateway, &name, Start::Versioned).await;
                let upload = Req::post(&format!("{name}/big")).query("uploads", "").send(gateway).await;
                UPLOADS.lock().insert(name, upload.element("UploadId").unwrap_or_default());
            })
        };
        let upload_of = |name: &str| UPLOADS.lock().get(name).cloned().unwrap_or_default();
        for cold in [false, true] {
            site.cold.set(cold);
            for (label, headers) in VARIANTS {
                site.sweep_with(&format!("copy with {label}"), Start::Nothing, |gateway, name| seeded(gateway, name), |name| {
                    with_headers(Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/obj")), headers)
                })
                .await;
                site.sweep_with(&format!("copy with the source key and {label}"), Start::Nothing, |gateway, name| seeded(gateway, name), |name| {
                    with_headers(Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{name}/obj")), headers)
                        .header("x-amz-copy-source-server-side-encryption-customer-algorithm", "AES256")
                        .header("x-amz-copy-source-server-side-encryption-customer-key", SSEC_KEY)
                        .header("x-amz-copy-source-server-side-encryption-customer-key-MD5", SSEC_MD5)
                })
                .await;
                site.sweep_with(&format!("upload part with {label}"), Start::Nothing, |gateway, name| started(gateway, name), |name| {
                    with_headers(Req::put(&format!("{name}/big")).query("partNumber", "1").query("uploadId", &upload_of(name)), headers).body("part data")
                })
                .await;
                site.sweep_with(&format!("copy a part with {label}"), Start::Nothing, |gateway, name| started(gateway, name), |name| {
                    with_headers(Req::put(&format!("{name}/big")).query("partNumber", "1").query("uploadId", &upload_of(name)).header("x-amz-copy-source", &format!("/{name}/obj")), headers)
                })
                .await;
            }
        }
    });
}
