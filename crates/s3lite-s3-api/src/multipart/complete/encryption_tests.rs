use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, request_with_metadata};
use crate::s3::Adapter;
use http::{HeaderMap, Method};
use s3lite_services::cmd::{AppState, SealRequest, new_encrypt_metadata_with, new_tier_config_mgr};
use s3lite_services::internal::{crypto, http as xhttp, kms};
use s3lite_types::cmd::ObjectInfo;
use s3s::S3;
use s3s::dto::{CompleteMultipartUploadInput, CompletedMultipartUpload, CompletedPart};
use std::sync::Arc;

#[tokio::test]
async fn completion_confirms_the_managed_encryption_of_the_completed_object() {
    let encryption: Arc<kms::KMS> = Arc::from(kms::new_builtin("archive-key", &[41; 32]).unwrap());
    let sealing_state = AppState::new();
    *sealing_state.cells.cfg.kms.write() = Some(encryption.clone());
    for (method, algorithm, key) in [
        (&crypto::S3 as &dyn crypto::Type, "AES256", None),
        (
            &crypto::S3KMS as &dyn crypto::Type,
            "aws:kms",
            Some("arn:aws:kms:archive-key"),
        ),
    ] {
        let mut written = ObjectInfo {
            bucket: "records".into(),
            name: "archive".into(),
            e_tag: "62109206880d38a4010a98e11243924a-1".into(),
            ..Default::default()
        };
        new_encrypt_metadata_with(
            sealing_state.host_ports(),
            SealRequest {
                kind: Some(method),
                key_id: "archive-key",
                key: &[],
                bucket: &written.bucket,
                object: &written.name,
                crypto_ctx: Default::default(),
            },
            &mut written.user_defined,
        )
        .await
        .unwrap();
        let (request, objects, _) = request_with_metadata(
            "CompleteMultipartUpload",
            ("records", "archive"),
            Method::POST,
            "/records/archive?uploadId=upload-1",
            HeaderMap::new(),
            CompleteMultipartUploadInput {
                bucket: "records".into(),
                key: "archive".into(),
                upload_id: "upload-1".into(),
                multipart_upload: Some(CompletedMultipartUpload {
                    parts: Some(vec![CompletedPart {
                        part_number: Some(1),
                        e_tag: crate::convert::etag("5d41402abc4b2a76b9719d911017c592"),
                        ..Default::default()
                    }]),
                }),
                ..Default::default()
            },
            ScriptedObjects {
                written,
                ..Default::default()
            },
            ScriptPolicy::default(),
            ScriptMetadata {
                object_lock_retention: Some(Default::default()),
                ..Default::default()
            },
        );
        let state = Prepared::of(&request.extensions).state;
        *state.cells.cfg.kms.write() = Some(encryption.clone());
        *state.tiers.tier_config_mgr.write() = Some(Arc::new(new_tier_config_mgr(&state.repl, state.host_ports())));

        let response = Adapter.complete_multipart_upload(request).await.unwrap();

        assert_eq!(objects.asked(), ["complete_multipart_upload upload-1 1"]);
        assert_eq!(
            response.output.e_tag.unwrap().value(),
            "62109206880d38a4010a98e11243924a-1"
        );
        assert_eq!(
            response
                .headers
                .get(xhttp::AMZ_SERVER_SIDE_ENCRYPTION)
                .map(|value| value.to_str().unwrap()),
            Some(algorithm)
        );
        assert_eq!(
            response
                .headers
                .get(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID)
                .map(|value| value.to_str().unwrap()),
            key
        );
    }
}
