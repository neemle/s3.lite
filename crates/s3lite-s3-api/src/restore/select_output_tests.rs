use super::*;
use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, request_with_metadata};
use http::{HeaderMap, Method};
use s3lite_ports::cmd::{RemoteVersionID, WarmBackendGetOpts};
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_services::cmd::{new_bucket_sse_config_sys, new_tier_config_mgr};
use s3lite_services::internal::kms;
use s3lite_services::pkg::policy;
use s3lite_types::cmd::BucketInfo;
use s3s::dto::{
    CSVInput, CSVOutput, Encryption, ExpressionType, FileHeaderInfo, InputSerialization, OutputLocation,
    OutputSerialization, RestoreRequestType, S3Location, SelectParameters, ServerSideEncryption,
};
use std::collections::HashMap;
use std::io::Cursor;
use std::time::Duration;
use tokio::io::AsyncRead;

const CSV: &[u8] = b"name,status\nincident,open\narchive,closed\n";

struct Archive;

type TierReader = Box<dyn AsyncRead + Unpin + Send>;

#[async_trait::async_trait]
impl WarmBackend for Archive {
    async fn put(&self, _: &str, _: TierReader, _: i64) -> anyhow::Result<RemoteVersionID> {
        unreachable!("SELECT restore only reads the archive")
    }

    async fn put_with_meta(
        &self,
        _: &str,
        _: TierReader,
        _: i64,
        _: HashMap<String, String>,
    ) -> anyhow::Result<RemoteVersionID> {
        unreachable!("SELECT restore only reads the archive")
    }

    async fn get_value(
        &self,
        object: &str,
        version: RemoteVersionID,
        range: WarmBackendGetOpts,
    ) -> anyhow::Result<TierReader> {
        assert_eq!(object, "tiered/archive.csv");
        assert_eq!(version.0, "archived-revision");
        let start = range.start_offset as usize;
        let end = start + range.length as usize;
        Ok(Box::new(Cursor::new(&CSV[start..end])))
    }

    async fn remove_entries(&self, _: &str, _: RemoteVersionID) -> anyhow::Result<()> {
        unreachable!("SELECT restore only reads the archive")
    }

    async fn in_use(&self) -> anyhow::Result<bool> {
        unreachable!("the configured archive is already available")
    }
}

fn select_request() -> (S3Request<RestoreObjectInput>, Arc<ScriptedObjects>) {
    let input = RestoreObjectInput {
        bucket: "records".into(),
        key: "archive.csv".into(),
        restore_request: Some(RestoreRequest {
            type_: Some(RestoreRequestType::from_static("SELECT")),
            select_parameters: Some(SelectParameters {
                expression: "SELECT s.name FROM S3Object s WHERE s.status = 'open'".into(),
                expression_type: ExpressionType::from_static("SQL"),
                input_serialization: InputSerialization {
                    csv: Some(CSVInput {
                        file_header_info: Some(FileHeaderInfo::from_static("USE")),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                output_serialization: OutputSerialization {
                    csv: Some(CSVOutput::default()),
                    ..Default::default()
                },
            }),
            output_location: Some(OutputLocation {
                s3: Some(S3Location {
                    bucket_name: "results".into(),
                    prefix: "open-incidents".into(),
                    encryption: Some(Encryption {
                        encryption_type: ServerSideEncryption::from_static("AES256"),
                        kms_context: None,
                        kms_key_id: None,
                    }),
                    ..Default::default()
                }),
            }),
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut archived = ObjectInfo {
        bucket: "records".into(),
        name: "archive.csv".into(),
        size: CSV.len() as i64,
        ..Default::default()
    };
    archived.transitioned_object.status = lifecycle::TRANSITION_COMPLETE.into();
    archived.transitioned_object.tier = "COLD".into();
    archived.transitioned_object.name = "tiered/archive.csv".into();
    archived.transitioned_object.version_id = "archived-revision".into();
    let (request, objects, _) = request_with_metadata(
        "RestoreObject",
        ("records", "archive.csv"),
        Method::POST,
        "/records/archive.csv?restore",
        HeaderMap::new(),
        input,
        ScriptedObjects {
            bucket: Some(BucketInfo {
                name: "results".into(),
                ..Default::default()
            }),
            object: Some(archived),
            written: ObjectInfo {
                bucket: "results".into(),
                ..Default::default()
            },
            ..Default::default()
        },
        ScriptPolicy::default(),
        ScriptMetadata {
            object_lock_retention: Some(Default::default()),
            ..Default::default()
        },
    );
    let state = Prepared::of(&request.extensions).state;
    let tiers = new_tier_config_mgr(&state.repl, state.host_ports());
    tiers.drivercache.write().insert("COLD".into(), Arc::new(Archive));
    state.tiers.tier_config_mgr.svc_set(Some(Arc::new(tiers)));
    let encryption = new_bucket_sse_config_sys(&state.buckets.bucket_metadata_sys);
    state.buckets.bucket_sse_config_sys.svc_set(Some(Arc::new(*encryption)));
    *state.cells.cfg.kms.write() = Some(Arc::from(kms::new_builtin("restore-output", &[3; 32]).unwrap()));
    (request, objects)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_select_restore_writes_to_the_path_returned_to_the_client() {
    let (request, objects) = select_request();

    let response = restore_object(request).await.unwrap();

    let path = response.output.restore_output_path.unwrap();
    let key = path.strip_prefix("results/").expect("the requested output bucket");
    assert!(key.starts_with("open-incidents/"));
    let put = format!("put_object {key}");
    tokio::time::timeout(Duration::from_secs(2), async {
        while !objects.asked().contains(&put) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("SELECT restore did not write the result at the advertised path");
}

#[tokio::test]
async fn restore_permissions_do_not_grant_write_access_to_the_output_bucket() {
    let (request, objects) = select_request();
    let state = Prepared::of(&request.extensions).state;
    state.buckets.policy_sys.svc_set(Some(Arc::new(ScriptPolicy {
        only: Some(vec![policy::RESTORE_OBJECT_ACTION]),
        ..Default::default()
    })));

    let error = restore_object(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::AccessDenied);
    assert_eq!(
        objects.asked(),
        ["get_object_info records archive.csv", "get_bucket_info results"]
    );
}
