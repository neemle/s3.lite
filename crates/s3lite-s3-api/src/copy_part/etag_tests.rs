use super::*;
use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptedObjects, StoredObject, headers, request};
use crate::s3::Adapter;
use http::Method;
use md5::{Digest, Md5};
use s3lite_services::cmd::{AppState, SealRequest, new_encrypt_metadata_with};
use s3lite_services::internal::kms;
use s3s::S3 as _;
use s3s::dto::CopySource;

#[tokio::test]
async fn upload_part_copy_uses_the_upload_encryption_for_the_etag() {
    const DATA: &[u8] = b"private archive part";
    let state = AppState::new();
    let kms: Arc<kms::KMS> = Arc::from(kms::new_builtin("multipart-key", &[71; 32]).unwrap());
    *state.cells.cfg.kms.write() = Some(kms.clone());
    let mut upload = MultipartInfo::default();
    let key = new_encrypt_metadata_with(
        state.host_ports(),
        SealRequest {
            kind: Some(&crypto::S3KMS), key_id: "multipart-key", key: &[],
            bucket: "records", object: "archive", crypto_ctx: Default::default(),
        },
        &mut upload.user_defined,
    ).await.unwrap();
    let digest = Md5::digest(DATA);
    let sealed = hex::encode(key.seal_e_tag(&digest));
    let input = UploadPartCopyInput::builder()
        .bucket("records".into()).key("archive".into()).upload_id("upload-1".into()).part_number(1)
        .copy_source(CopySource::Bucket { bucket: "records".into(), key: "source".into(), version_id: None })
        .build().unwrap();
    let (request, objects) = request(
        "UploadPartCopy", ("records", "archive"), Method::PUT, "/records/archive?partNumber=1&uploadId=upload-1",
        headers(&[
            (xhttp::AMZ_COPY_SOURCE, "/records/source"),
            (xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "AES256"),
        ]),
        input,
        ScriptedObjects {
            upload,
            part: PartInfo { e_tag: sealed.clone(), ..Default::default() },
            stored_object: Some(StoredObject {
                info: ObjectInfo { bucket: "records".into(), name: "source".into(), size: DATA.len() as i64, ..Default::default() },
                data: DATA.to_vec(),
            }),
            ..Default::default()
        },
    );
    *Prepared::of(&request.extensions).state.cells.cfg.kms.write() = Some(kms);

    let response = Adapter.upload_part_copy(request).await.unwrap();

    assert_eq!(response.headers[xhttp::AMZ_SERVER_SIDE_ENCRYPTION], "aws:kms");
    assert_eq!(response.output.copy_part_result.unwrap().e_tag.unwrap().value(), &sealed[sealed.len() - 32..]);
    assert_eq!(objects.copied_parts.lock().len(), 1);
}
