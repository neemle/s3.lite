use super::*;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, headers, request_with_metadata};
use crate::frames::tests::frame;
use s3lite_services::internal::bucket::encryption::Algorithm;
use s3lite_types::reloc::ilm::{Encryption, MetadataEntry};
use std::io::Write as _;

#[tokio::test]
async fn select_destination_preserves_source_identity_and_omits_unspecified_output_headers() {
    let (request, _, _) = request_with_metadata(
        "RestoreObject",
        ("records", "archive.csv"),
        Method::POST,
        "/records/archive.csv?restore&X-Amz-Credential=archivist%2F20261130%2Fus-east-1%2Fs3%2Faws4_request&X-Amz-Date=20261130T120000Z&X-Amz-Signature=source-signature",
        headers(&[("host", "archive.example"), ("user-agent", "archive-client/1")]),
        (),
        ScriptedObjects::default(),
        ScriptPolicy::default(),
        ScriptMetadata::default(),
    );
    let location = S3Location {
        bucket_name: "results".into(),
        prefix: "restore output".into(),
        encryption: Encryption { encryption_type: Algorithm("AES256".into()), ..Default::default() },
        ..Default::default()
    };

    let Destination(destination) = Destination::prepare(&Cx::of(&request), &location).await.unwrap();

    assert_eq!(destination.input.bucket, "results");
    assert!(destination.input.key.starts_with("restore output/"));
    assert!(destination.uri.path().starts_with("/results/restore%20output/"));
    let head = &Prepared::of(&destination.extensions).head;
    assert_eq!(head.form().get_value("X-Amz-Credential"), "archivist/20261130/us-east-1/s3/aws4_request");
    assert_eq!(head.form().get_value("X-Amz-Date"), "20261130T120000Z");
    assert!(!head.form().contains_key("X-Amz-Signature"));
    assert_eq!(destination.headers["host"], "archive.example");
    assert_eq!(destination.headers["user-agent"], "archive-client/1");
    assert_eq!(destination.headers["x-amz-server-side-encryption"], "AES256");
    assert!(!destination.headers.contains_key("x-amz-storage-class"));
    assert!(!destination.headers.contains_key("x-amz-tagging"));
}

#[test]
fn select_destination_rejects_metadata_that_cannot_be_written_as_http_headers() {
    let (request, _, _) = request_with_metadata(
        "RestoreObject",
        ("records", "archive.csv"),
        Method::POST,
        "/records/archive.csv?restore",
        HeaderMap::new(),
        (),
        ScriptedObjects::default(),
        ScriptPolicy::default(),
        ScriptMetadata::default(),
    );
    let context = Cx::of(&request);
    for (name, value) in [("report", "two\nlines"), ("report name", "archive")] {
        let location = S3Location {
            user_metadata: vec![MetadataEntry { name: name.into(), value: value.into() }],
            ..Default::default()
        };

        let error = destination_headers(&context, &location).unwrap_err();

        assert_eq!(error.code(), &s3s::S3ErrorCode::InvalidArgument);
    }
}

#[test]
fn a_missing_temporary_directory_refuses_select_output_staging() {
    let directory = std::env::temp_dir().join(must_get_uuid());

    let Err(error) = SelectRecords::new(&directory) else {
        panic!("staging must fail when the temporary directory is missing");
    };

    assert_eq!(error.kind(), io::ErrorKind::NotFound);
}

#[test]
fn a_select_result_without_an_end_event_cannot_be_uploaded() {
    let records = SelectRecords::new(&std::env::temp_dir()).unwrap();

    let error = records.upload().unwrap_err();

    assert_eq!(error.to_string(), "SELECT restore did not finish writing records");
}

#[tokio::test]
async fn select_restore_returns_a_staging_failure_or_the_destination_encryption_error() {
    use s3lite_services::cmd::new_bucket_sse_config_sys;
    use s3lite_types::reloc::api_errors::ERR_KMS_NOT_CONFIGURED;

    for complete in [false, true] {
        let (request, objects, _) = request_with_metadata(
            "RestoreObject", ("records", "archive.csv"), Method::POST, "/records/archive.csv?restore",
            HeaderMap::new(), (), ScriptedObjects::default(), ScriptPolicy::default(),
            ScriptMetadata { object_lock_retention: Some(Default::default()), ..Default::default() },
        );
        let context = Cx::of(&request);
        let buckets = &context.state.buckets;
        let encryption = new_bucket_sse_config_sys(&buckets.bucket_metadata_sys);
        buckets.bucket_sse_config_sys.svc_set(Some(Arc::new(*encryption)));
        let location = S3Location {
            bucket_name: "results".into(),
            prefix: "archive".into(),
            encryption: Encryption { encryption_type: Algorithm("AES256".into()), ..Default::default() },
            ..Default::default()
        };
        let destination = Destination::prepare(&context, &location).await.unwrap();
        let mut records = SelectRecords::new(&std::env::temp_dir()).unwrap();
        if complete {
            records.write_all(&frame(&[(":message-type", "event"), (":event-type", "End")], b"")).unwrap();
        }

        let error = destination.store(records).await.unwrap_err();

        if complete {
            let code = error.downcast_ref::<s3s::S3Error>().unwrap().code();
            assert_eq!(code, crate::errors::from_code(ERR_KMS_NOT_CONFIGURED).code());
        } else {
            assert_eq!(error.to_string(), "SELECT restore did not finish writing records");
        }
        assert!(objects.put_writes.lock().is_empty());
    }
}

#[cfg(unix)]
#[test]
fn a_select_restore_aborts_if_the_staging_path_cannot_be_unlinked() {
    let path = std::env::temp_dir().join(format!("s3lite-select-test-{}", must_get_uuid()));
    let failure = open_spool(&path, |_| Err(io::ErrorKind::PermissionDenied.into()));
    std::fs::remove_file(&path).unwrap();

    assert_eq!(failure.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
}

#[cfg(unix)]
mod file_failures {
    use super::*;
    use std::io::SeekFrom;

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Failure {
        Write,
        Rewind,
        Clone,
    }

    impl io::Write for Failure {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            assert!(*self == Self::Write);
            Err(io::ErrorKind::StorageFull.into())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Seek for Failure {
        fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
            assert_eq!(position, SeekFrom::Start(0));
            if *self == Self::Rewind {
                return Err(io::ErrorKind::NotSeekable.into());
            }
            Ok(0)
        }
    }

    impl SpoolFile for Failure {
        fn clone_for_upload(&self) -> io::Result<File> {
            assert!(*self == Self::Clone);
            Err(io::Error::other("could not duplicate the staging file descriptor"))
        }
    }

    fn spool(file: Failure, size: i64) -> SelectRecords {
        SelectRecords(Arc::new(Mutex::new(Spool {
            file: Box::new(file),
            frames: FrameDecoder::default(),
            size,
            complete: false,
        })))
    }

    #[test]
    fn running_out_of_disk_space_refuses_the_records_and_leaves_the_size_unchanged() {
        let mut records = spool(Failure::Write, 0);
        let data = frame(&[(":message-type", "event"), (":event-type", "Records")], b"matched record\n");

        let error = records.write_all(&data).unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::StorageFull);
        assert_eq!(records.0.lock().size, 0);
        assert!(records.upload().is_err());
    }

    #[test]
    fn a_completed_spool_that_cannot_be_rewound_or_cloned_does_not_start_an_upload() {
        for (failure, kind) in [(Failure::Rewind, io::ErrorKind::NotSeekable), (Failure::Clone, io::ErrorKind::Other)] {
            let mut records = spool(failure, 0);
            records.write_all(&frame(&[(":message-type", "event"), (":event-type", "End")], b"")).unwrap();

            let error = records.upload().unwrap_err();

            assert_eq!(error.downcast_ref::<io::Error>().unwrap().kind(), kind);
        }
    }

    #[test]
    fn adding_records_past_the_maximum_object_size_is_rejected_before_the_write() {
        let limit = s3lite_services::cmd::GLOBAL_MAX_OBJECT_SIZE;
        let mut records = spool(Failure::Clone, limit);
        let event = frame(&[(":message-type", "event"), (":event-type", "Records")], b"x");

        let error = records.write_all(&event).unwrap_err();

        assert_eq!(error.to_string(), "SELECT restore result exceeds the object size limit");
        assert_eq!(records.0.lock().size, limit);
    }

    #[test]
    fn an_engine_error_does_not_complete_the_spool() {
        let mut records = spool(Failure::Clone, 0);
        let event = frame(&[(":message-type", "error"), (":error-code", "InternalError"), (":error-message", "archive no longer readable")], b"");

        let error = records.write_all(&event).unwrap_err();

        assert!(error.to_string().contains("archive no longer readable"));
        assert_eq!(records.upload().unwrap_err().to_string(), "SELECT restore did not finish writing records");
    }
}
