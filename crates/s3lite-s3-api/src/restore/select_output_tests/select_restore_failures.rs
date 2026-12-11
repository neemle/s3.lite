use super::*;

const CSV: &[u8] = b"name,status\nincident,open\narchive,closed\n";

struct Archive {
    read_error: Option<std::io::ErrorKind>,
}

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
        if let Some(error) = self.read_error {
            return Err(std::io::Error::from(error).into());
        }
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

pub(super) fn select_request() -> (S3Request<RestoreObjectInput>, Arc<ScriptedObjects>) {
    select_request_with_archive(Archive { read_error: None })
}

fn select_request_with_archive(archive: Archive) -> (S3Request<RestoreObjectInput>, Arc<ScriptedObjects>) {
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
                    storage_class: Some(StorageClass::from_static("REDUCED_REDUNDANCY")),
                    tagging: Some(Tagging {
                        tag_set: vec![Tag {
                            key: Some("classification".into()),
                            value: Some("report".into()),
                        }],
                    }),
                    user_metadata: Some(vec![MetadataEntry {
                        name: Some("report-source".into()),
                        value: Some("archive".into()),
                    }]),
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
    tiers.drivercache.write().insert("COLD".into(), Arc::new(archive));
    state.tiers.tier_config_mgr.svc_set(Some(Arc::new(tiers)));
    let encryption = new_bucket_sse_config_sys(&state.buckets.bucket_metadata_sys);
    state.buckets.bucket_sse_config_sys.svc_set(Some(Arc::new(*encryption)));
    *state.cells.cfg.kms.write() = Some(Arc::from(kms::new_builtin("restore-output", &[3; 32]).unwrap()));
    (request, objects)
}

// Await the worker directly so the tests can inspect its outcome and the destination state.
async fn run_select_restore(
    request: &S3Request<RestoreObjectInput>,
    info: ObjectInfo,
    spool_dir: &std::path::Path,
) -> anyhow::Result<()> {
    let cx = Cx::of(request);
    let rreq = Arc::new(parse_request(&cx, request.input.restore_request.as_ref().unwrap()).await?);
    let destination = Destination::prepare(&cx, &rreq.output_location.s3).await?;
    let parameters = rreq.select_parameters.clone().unwrap();
    let job = Job {
        cx,
        bucket: request.input.bucket.clone(),
        key: request.input.key.clone(),
        rreq,
        info,
        opts: ObjectOptions::default(),
        expiry: Default::default(),
        event: EventArgs::default(),
    };
    select(&job, &parameters, destination, spool_dir).await
}

#[tokio::test]
async fn a_select_restore_cannot_write_output_when_the_staging_directory_disappears() {
    let (request, objects) = select_request();
    let spool_dir = std::env::temp_dir().join(s3lite_types::reloc::misc::must_get_uuid());
    let info = objects.object.clone().unwrap();

    let error = run_select_restore(&request, info, &spool_dir).await.unwrap_err();

    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::NotFound);
    assert!(objects.put_writes.lock().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_select_restore_cannot_write_output_when_the_archive_read_fails() {
    let (request, objects) = select_request_with_archive(Archive { read_error: Some(std::io::ErrorKind::ConnectionReset) });
    let info = objects.object.clone().unwrap();

    let error = run_select_restore(&request, info, &std::env::temp_dir()).await.unwrap_err();

    assert!(format!("{error:#}").to_lowercase().contains("connection reset"), "{error:#}");
    assert!(objects.put_writes.lock().is_empty());
}

#[tokio::test]
async fn a_select_restore_refuses_corrupt_compression_size_metadata() {
    use s3lite_types::reloc::{misc::COMPRESSION_ALGORITHM_V2, reserved::RESERVED_METADATA_PREFIX};

    let (request, objects) = select_request();
    let mut info = objects.object.clone().unwrap();
    info.user_defined.insert(format!("{RESERVED_METADATA_PREFIX}compression"), COMPRESSION_ALGORITHM_V2.into());
    info.user_defined.insert(format!("{RESERVED_METADATA_PREFIX}actual-size"), "corrupt".into());

    let error = run_select_restore(&request, info, &std::env::temp_dir()).await.unwrap_err();

    let api = s3lite_services::cmd::to_api_error(&s3lite_ctx::Ctx::background(), &error);
    assert_eq!(api.code, "XS3liteInvalidDecompressedSize");
    assert!(objects.put_writes.lock().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_select_restore_cannot_write_output_when_csv_formatting_fails() {
    let (mut request, objects) = select_request();
    let query = request.input.restore_request.as_mut().unwrap().select_parameters.as_mut().unwrap();
    query.output_serialization.csv.as_mut().unwrap().field_delimiter = Some(String::new());
    let info = objects.object.clone().unwrap();

    let error = run_select_restore(&request, info, &std::env::temp_dir()).await.unwrap_err();

    assert!(format!("{error:#}").contains("index out of range"), "{error:#}");
    assert!(objects.put_writes.lock().is_empty());
}

#[tokio::test]
async fn a_select_restore_cannot_specify_negative_restore_days() {
    let (mut request, objects) = select_request();
    request.input.restore_request.as_mut().unwrap().days = Some(-1);

    let error = Adapter.restore_object(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::MalformedXML);
    assert!(error.message().unwrap().contains("Days cannot be specified with SELECT restore request"));
    assert_eq!(objects.asked(), ["get_object_info records archive.csv"]);
    assert!(objects.put_writes.lock().is_empty());
}

#[tokio::test]
async fn a_select_restore_rejects_malformed_sql_before_preparing_the_destination() {
    let (mut request, objects) = select_request();
    let select = request.input.restore_request.as_mut().unwrap().select_parameters.as_mut().unwrap();
    select.expression = "SELECT FROM".into();

    let error = Adapter.restore_object(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::MalformedXML);
    assert_eq!(objects.asked(), ["get_object_info records archive.csv"]);
    assert!(objects.put_writes.lock().is_empty());
}
