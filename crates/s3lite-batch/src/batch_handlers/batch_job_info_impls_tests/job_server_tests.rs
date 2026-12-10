use super::*;

#[tokio::test]
async fn a_job_of_a_kind_the_server_does_not_run_has_no_report_to_persist() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let mut info = expire_record();

    let error = info.update_after(&ctx, &store, Duration::ZERO, &BatchJobRequest::default()).await.expect_err("an unknown kind has no report layout");
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument));
    assert!(store.documents.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_report_of_a_job_with_a_submitter_carries_the_authorized_version() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let mut info = expire_record();
    let mut job = expire_request();
    job.submitter = Some(Arc::new(BatchJobSubmitter { version: 1, type_: "user".to_string(), access_key: "AKIALICE".to_string(), parent_user: "alice".to_string(), ..Default::default() }));

    info.update_after(&ctx, &store, Duration::ZERO, &job).await.expect("an authorized job persists its record too");
    let path = info.get_job_report_path().expect("an expire job writes an expire report");
    let data = store.documents.lock().unwrap()[&path].clone();
    assert_eq!(u16::from_le_bytes([data[2], data[3]]), BATCH_AUTHORIZED_REPORT_VERSION, "the header says the job acted as a submitter");

    let mut read_back = BatchJobInfo { job_type: admin_types::BATCH_JOB_EXPIRE.to_string(), ..Default::default() };
    read_back.load_by_path(&ctx, &store, &path).await.expect("the authorized version is accepted by the reader");
    assert_eq!(read_back.job_id, "job-1");
}

#[tokio::test]
async fn a_report_of_another_format_is_refused() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let mut info = expire_record();
    info.update_after(&ctx, &store, Duration::ZERO, &expire_request()).await.expect("the report is written");
    let path = info.get_job_report_path().expect("an expire job writes an expire report");

    let mut data = store.documents.lock().unwrap()[&path].clone();
    data[..2].copy_from_slice(&9u16.to_le_bytes());
    store.documents.lock().unwrap().insert(path.clone(), data);

    let error = BatchJobInfo { job_type: admin_types::BATCH_JOB_EXPIRE.to_string(), ..Default::default() }.load_by_path(&ctx, &store, &path).await.expect_err("a format the server does not know");
    assert!(error.to_string().contains("unknown format: 9"), "{error}");
}

#[tokio::test]
async fn a_report_of_another_version_is_refused() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let mut info = expire_record();
    info.update_after(&ctx, &store, Duration::ZERO, &expire_request()).await.expect("the report is written");
    let path = info.get_job_report_path().expect("an expire job writes an expire report");

    let mut data = store.documents.lock().unwrap()[&path].clone();
    data[2..4].copy_from_slice(&7u16.to_le_bytes());
    store.documents.lock().unwrap().insert(path.clone(), data);

    let error = BatchJobInfo { job_type: admin_types::BATCH_JOB_EXPIRE.to_string(), ..Default::default() }.load_by_path(&ctx, &store, &path).await.expect_err("neither the version of the kind nor the authorized one");
    assert!(error.to_string().contains("unknown version: 7"), "{error}");
}

#[tokio::test]
async fn a_report_that_holds_nothing_beyond_its_header_is_refused() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let path = path_join(&[BATCH_JOB_REPORTS_PREFIX, "job-1", BATCH_EXPIRE_NAME]);
    store.documents.lock().unwrap().insert(path.clone(), vec![1, 0, 1, 0]);

    let error = BatchJobInfo { job_type: admin_types::BATCH_JOB_EXPIRE.to_string(), ..Default::default() }.load_by_path(&ctx, &store, &path).await.expect_err("a header with no record behind it");
    assert_eq!(error.to_string(), "expire: no data");
}

#[tokio::test]
async fn a_record_of_a_progress_version_the_server_does_not_read_is_refused() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let path = path_join(&[BATCH_JOB_REPORTS_PREFIX, "job-1", BATCH_EXPIRE_NAME]);
    let body = BatchJobInfo { version: 0, job_id: "job-1".to_string(), job_type: admin_types::BATCH_JOB_EXPIRE.to_string(), ..Default::default() }.encode_msg(Vec::new());
    let mut data: Vec<u8> = 1u16.to_le_bytes().to_vec();
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&body);
    store.documents.lock().unwrap().insert(path.clone(), data);

    let error = BatchJobInfo { job_type: admin_types::BATCH_JOB_EXPIRE.to_string(), ..Default::default() }.load_by_path(&ctx, &store, &path).await.expect_err("the record is of a version nobody writes");
    assert!(error.to_string().contains("unexpected batch expire meta version: 0"), "{error}");
}

#[tokio::test]
async fn a_missing_report_is_no_such_job_and_only_then_is_the_record_initialised() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let path = path_join(&[BATCH_JOB_REPORTS_PREFIX, "job-1", BATCH_EXPIRE_NAME]);

    let error = expire_record().load(&ctx, &store, &expire_request()).await.expect_err("no report was ever written");
    assert!(s3lite_errkit::has(&error, &BatchError::NoSuchJob));

    store.bad_reads.lock().unwrap().insert(path);
    let error = expire_record().load_or_init(&ctx, &store, &expire_request()).await.expect_err("the store could not answer");
    assert_eq!(error.to_string(), "metadata read failed", "an outage is not treated as a job that never ran");
}

#[tokio::test]
async fn a_path_that_is_not_a_batch_report_is_refused_before_any_read() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();

    let error = expire_record().load_by_path(&ctx, &store, "batch-jobs/reports/job-1/notes.txt").await.expect_err("no job kind writes that file");
    assert_eq!(error.to_string(), "no supported batch job request specified");
    assert!(store.reads.lock().unwrap().is_empty(), "the store was not asked at all");
}

#[tokio::test]
async fn a_request_that_is_no_kind_of_job_has_no_report_to_load() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();

    let error = expire_record().load(&ctx, &store, &BatchJobRequest::default()).await.expect_err("the request names the report that belongs to the job");

    assert_eq!(error.to_string(), "unknown job type", "the request of no kind names no report: {error}");
    assert!(store.reads.lock().unwrap().is_empty(), "the store is not asked for a report the request cannot name");
}

#[tokio::test]
async fn a_record_of_a_kind_the_server_does_not_run_is_never_persisted() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let mut info = expire_record();
    info.job_type = "teleport".to_string();

    let error = info.update_after(&ctx, &store, Duration::ZERO, &expire_request()).await.expect_err("the record names a kind with no report file");

    assert!(error.to_string().contains("unknown job type: teleport"), "the kind of the record is what cannot be written: {error}");
    assert!(store.documents.lock().unwrap().is_empty(), "nothing reached the store for a record of an unknown kind");
}

#[tokio::test]
async fn a_report_whose_record_is_not_a_message_is_refused() {
    let ctx = Ctx::background();
    let store = BatchObjects::default();
    let path = path_join(&[BATCH_JOB_REPORTS_PREFIX, "job-1", BATCH_EXPIRE_NAME]);
    store.documents.lock().unwrap().insert(path.clone(), vec![1, 0, 1, 0, 0xc1, 0xc1, 0xc1]);

    let error = BatchJobInfo { job_type: admin_types::BATCH_JOB_EXPIRE.to_string(), ..Default::default() }.load_by_path(&ctx, &store, &path).await.expect_err("behind the header there is no record at all");

    assert!(!error.to_string().is_empty(), "the decoder says what it could not read: {error}");
    assert!(store.reads.lock().unwrap().len() == 1, "the damaged report was read once: {:?}", store.reads.lock().unwrap());
}
