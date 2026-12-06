use super::*;
use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptedObjects, headers, request};
use http::Method;
use s3lite_services::cmd::{AppState, AuthCtx, SealRequest, new_encrypt_metadata_with, new_iam_handle};
use s3lite_services::internal::{auth, logger};
use s3lite_services::s3_client::signer::{SignParams, SignRequest, sign_v4};
use s3lite_time::Timestamp;

const FIVE_GIB: i64 = 5 * (1 << 30);
const URI: &str = "/records/archive?partNumber=1&uploadId=upload-1";

#[tokio::test]
async fn upload_part_limits_the_declared_client_payload_to_five_gib() {
    for size in [FIVE_GIB, FIVE_GIB + 1] {
        let (request, _) = request(
            "UploadPart", ("records", "archive"), Method::PUT, URI,
            headers(&[("content-length", &size.to_string())]),
            UploadPartInput {
                bucket: "records".into(), key: "archive".into(), part_number: 1,
                upload_id: "upload-1".into(), content_length: Some(size), ..Default::default()
            },
            ScriptedObjects::default(),
        );

        let prepared = PartJob::prepare(&request).await;

        if size == FIVE_GIB {
            assert_eq!(prepared.ok().expect("five GiB is a valid part").size, FIVE_GIB);
        } else {
            let error = prepared.err().expect("a multipart part cannot exceed five GiB");
            assert_eq!(error.code(), &s3s::S3ErrorCode::EntityTooLarge);
        }
    }
}

#[tokio::test]
async fn upload_part_does_not_apply_the_public_limit_to_a_trusted_replica_part() {
    // A full-size SSE-C part is larger on the wire because it is framed ciphertext.
    let size = ObjectInfo { size: FIVE_GIB, ..Default::default() }.encrypted_size();
    let config = AppState::new();
    let mut upload = MultipartInfo::default();
    new_encrypt_metadata_with(
        config.host_ports(),
        SealRequest {
            kind: Some(&crypto::SSEC), key_id: "", key: &[29; 32], bucket: "records", object: "archive",
            crypto_ctx: Default::default(),
        },
        &mut upload.user_defined,
    ).await.unwrap();
    upload.user_defined.insert(xhttp::AMZ_BUCKET_REPLICATION_STATUS.into(), "REPLICA".into());
    let credentials = auth::create_credentials("fixture-peer", "fixture-secret").unwrap();
    let mut signed = SignRequest {
        method: "PUT".into(),
        host: "s3.example".into(),
        path: "/records/archive".into(),
        query: vec![("partNumber".into(), "1".into()), ("uploadId".into(), "upload-1".into())],
        headers: vec![
            ("content-length".into(), size.to_string()),
            (xhttp::SRV_SOURCE_REPLICATION_REQUEST.get().into(), "true".into()),
        ],
    };
    sign_v4(
        &mut signed,
        &SignParams::new(&credentials.access_key, &credentials.secret_key, "", "us-east-1"),
        "UNSIGNED-PAYLOAD",
        Timestamp::now(),
    );
    let request_headers = signed.headers.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect::<Vec<_>>();
    let (request, _) = request(
        "UploadPart", ("records", "archive"), Method::PUT, URI, headers(&request_headers),
        UploadPartInput {
            bucket: "records".into(), key: "archive".into(), part_number: 1,
            upload_id: "upload-1".into(), content_length: Some(size), ..Default::default()
        },
        ScriptedObjects { upload, ..Default::default() },
    );
    let prepared = Prepared::of(&request.extensions);
    let state = prepared.state;
    *state.iam.active_cred.write() = credentials.clone();
    state.iam.iam_sys.svc_set(Some(new_iam_handle(AuthCtx::of(state))));
    let info = logger::request_info(&prepared.ctx);
    info.set_cred(credentials);
    info.set_owner(true);

    let job = PartJob::prepare(&request).await.ok().expect("a replica can carry a full-size encrypted part");

    assert!(job.w.trust.replica);
    assert_eq!(job.size, size);
    assert!(size > FIVE_GIB);
}
