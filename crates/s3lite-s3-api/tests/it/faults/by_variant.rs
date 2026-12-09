//! The multipart uploads and the part copies in every variant that adds a step to them (a key of the customer, of the server, of
//! the key service; compression; every kind of checksum; the numbers and the headers that are refused), each run once for every
//! storage call that fails in turn, and once for every method of the object layer that fails.
use crate::tests::faults::bucket_failing::{prepare, site, site_with};
use crate::tests::faults::by_method::{Case, Seed, SSEC_KEY, SSEC_MD5, after, case, complete_of, started, upload_of};
use crate::tests::faults::constants::{LIFECYCLE, PARTS, UPLOADS};
use crate::tests::faults::start::Start;
use crate::tests::{Req, Setup, run};

mod multipart_variants;
mod copy_variants;
mod select_variants;
mod read_variants;
mod replica_variants;
mod delete_and_list_variants;
mod digest_variants;
mod version_and_odd_variants;
pub(crate) use copy_variants::*;
pub(crate) use select_variants::*;
pub(crate) use multipart_variants::*;
pub(crate) use digest_variants::*;
pub(crate) use version_and_odd_variants::*;
pub(crate) use read_variants::*;
pub(crate) use replica_variants::*;
pub(crate) use delete_and_list_variants::*;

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
