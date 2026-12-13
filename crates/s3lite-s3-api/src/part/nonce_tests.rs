//! Every upload of a part must encrypt under a fresh DARE nonce: the part key depends only on the upload and the part
//! number, so two uploads of one part that share the nonce share the whole keystream.
use super::*;
use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptedObjects, StoredObject, headers, request};
use crate::s3::Adapter;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use bytes::Bytes;
use http::Method;
use md5::{Digest, Md5};
use s3lite_services::cmd::{AppState, SealRequest, new_encrypt_metadata_with};
use s3lite_services::internal::kms;
use s3s::S3 as _;
use s3s::dto::{CopySource, StreamingBlob, UploadPartCopyInput};
use std::io::{Cursor, Read};

const BUCKET: &str = "records";
const OBJECT: &str = "archive";
const URI: &str = "/records/archive?partNumber=4&uploadId=upload-1";
/// Two different contents, then the second one again (a client retry).
const CONTENTS: [&[u8]; 3] = [
    b"first content of part four",
    b"other content of part four",
    b"other content of part four",
];

#[derive(Clone, Copy)]
enum Via {
    Body,
    Copy,
}

/// A client key made for this run: 32 hex characters.
fn fresh_key() -> [u8; 32] {
    uuid::Uuid::new_v4()
        .simple()
        .to_string()
        .into_bytes()
        .try_into()
        .unwrap()
}

struct Upload {
    info: MultipartInfo,
    key: crypto::ObjectKey,
    kms: Arc<kms::KMS>,
    customer: bool,
    client_key: [u8; 32],
}

impl Upload {
    async fn start(kind: &'static dyn crypto::Type, customer: bool) -> Upload {
        let state = AppState::new();
        let kms: Arc<kms::KMS> = Arc::from(kms::new_builtin("nonce-key", &[53; 32]).unwrap());
        *state.cells.cfg.kms.write() = Some(kms.clone());
        let mut info = MultipartInfo::default();
        let client_key = fresh_key();
        let seal = SealRequest {
            kind: Some(kind),
            key_id: if customer { "" } else { "nonce-key" },
            key: if customer { &client_key } else { &[] },
            bucket: BUCKET,
            object: OBJECT,
            crypto_ctx: Default::default(),
        };
        let key = new_encrypt_metadata_with(state.host_ports(), seal, &mut info.user_defined)
            .await
            .unwrap();
        Upload {
            info,
            key,
            kms,
            customer,
            client_key,
        }
    }

    fn headers(&self) -> HeaderMap {
        if !self.customer {
            return HeaderMap::new();
        }
        headers(&[
            (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, "AES256"),
            (
                xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY,
                &STANDARD.encode(self.client_key),
            ),
            (
                xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5,
                &STANDARD.encode(Md5::digest(self.client_key)),
            ),
        ])
    }

    fn script(&self, source: &[u8]) -> ScriptedObjects {
        ScriptedObjects {
            upload: self.info.clone(),
            part: PartInfo {
                e_tag: hex::encode(self.key.seal_e_tag(&Md5::digest(source))),
                ..Default::default()
            },
            stored_object: Some(StoredObject {
                info: ObjectInfo {
                    bucket: BUCKET.into(),
                    name: "source".into(),
                    size: source.len() as i64,
                    ..Default::default()
                },
                data: source.to_vec(),
            }),
            ..Default::default()
        }
    }

    fn admit<T>(&self, request: &mut S3Request<T>) {
        let prepared = request.extensions.get_mut::<Prepared>().unwrap();
        Arc::make_mut(&mut prepared.head).secure = true;
        *prepared.state.cells.cfg.kms.write() = Some(self.kms.clone());
    }

    /// Uploads part 4 with this content and returns the bytes handed to the object layer.
    async fn put(&self, via: Via, content: &'static [u8]) -> Vec<u8> {
        match via {
            Via::Body => self.put_body(content).await,
            Via::Copy => self.put_copy(content).await,
        }
    }

    async fn put_body(&self, content: &'static [u8]) -> Vec<u8> {
        let input = UploadPartInput {
            bucket: BUCKET.into(),
            key: OBJECT.into(),
            upload_id: "upload-1".into(),
            part_number: 4,
            content_length: Some(content.len() as i64),
            body: Some(StreamingBlob::from_bytes(Bytes::from_static(content))),
            ..Default::default()
        };
        let (mut request, objects) = request(
            "UploadPart",
            (BUCKET, OBJECT),
            Method::PUT,
            URI,
            self.headers(),
            input,
            self.script(content),
        );
        self.admit(&mut request);

        Adapter.upload_part(request).await.unwrap();

        let writes = objects.part_writes.lock();
        writes[0].bytes.clone()
    }

    async fn put_copy(&self, content: &'static [u8]) -> Vec<u8> {
        let input = copy_input();
        let mut head = self.headers();
        head.insert(
            xhttp::AMZ_COPY_SOURCE,
            http::HeaderValue::from_static("/records/source"),
        );
        let (mut request, objects) = request(
            "UploadPartCopy",
            (BUCKET, OBJECT),
            Method::PUT,
            URI,
            head,
            input,
            self.script(content),
        );
        self.admit(&mut request);

        Adapter.upload_part_copy(request).await.unwrap();

        let parts = objects.copied_parts.lock();
        parts[0].2.bytes.clone()
    }

    fn decrypt(&self, stored: &[u8]) -> Vec<u8> {
        let config = sio::Config {
            key: self.key.derive_part_key(4).to_vec(),
            ..Default::default()
        };
        let mut reader: Box<dyn Read + Send> = sio::decrypt_reader(Cursor::new(stored.to_vec()), config).unwrap();
        let mut plain = Vec::new();
        reader.read_to_end(&mut plain).unwrap();
        plain
    }
}

fn copy_input() -> UploadPartCopyInput {
    UploadPartCopyInput::builder()
        .bucket(BUCKET.into())
        .key(OBJECT.into())
        .upload_id("upload-1".into())
        .part_number(4)
        .copy_source(CopySource::Bucket {
            bucket: BUCKET.into(),
            key: "source".into(),
            version_id: None,
        })
        .build()
        .unwrap()
}

/// The random value of the first DARE 2.0 package (header bytes 4..16) without the final-package bit.
fn stream_random(stored: &[u8]) -> [u8; 12] {
    let mut random: [u8; 12] = stored[4..16].try_into().unwrap();
    random[0] &= 0x7f;
    random
}

async fn every_upload_of_a_part_has_its_own_nonce(kind: &'static dyn crypto::Type, customer: bool, via: Via) {
    let upload = Upload::start(kind, customer).await;
    let mut seen = Vec::new();
    for content in CONTENTS {
        let stored = upload.put(via, content).await;

        assert_eq!(upload.decrypt(&stored), content);
        let random = stream_random(&stored);
        assert!(!seen.contains(&random), "two uploads of one part share key and nonce");
        seen.push(random);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_sse_s3_part_uploaded_again_gets_a_new_nonce() {
    every_upload_of_a_part_has_its_own_nonce(&crypto::S3, false, Via::Body).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_sse_kms_part_uploaded_again_gets_a_new_nonce() {
    every_upload_of_a_part_has_its_own_nonce(&crypto::S3KMS, false, Via::Body).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_sse_c_part_uploaded_again_gets_a_new_nonce() {
    every_upload_of_a_part_has_its_own_nonce(&crypto::SSEC, true, Via::Body).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_sse_s3_part_copied_again_gets_a_new_nonce() {
    every_upload_of_a_part_has_its_own_nonce(&crypto::S3, false, Via::Copy).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_sse_kms_part_copied_again_gets_a_new_nonce() {
    every_upload_of_a_part_has_its_own_nonce(&crypto::S3KMS, false, Via::Copy).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_sse_c_part_copied_again_gets_a_new_nonce() {
    every_upload_of_a_part_has_its_own_nonce(&crypto::SSEC, true, Via::Copy).await;
}
