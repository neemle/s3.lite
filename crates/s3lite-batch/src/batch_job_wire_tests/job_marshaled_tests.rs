use super::*;

#[test]
fn the_submitter_binding_of_a_job_is_marshaled_and_read_back() {
    let bytes = submitter().marshal_msg(Vec::new()).unwrap();
    let mut read = BatchJobSubmitter::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(read.version, 2);
    assert_eq!(read.type_, "iam-policy");
    assert_eq!(read.access_key, "jobsubmitter");
    assert_eq!(read.parent_user, "admin");
    assert_eq!(read.updated_at, Timestamp::from_secs_nanos(1_700_000_000, 500));
    assert_eq!(read.revoked_before, Timestamp::from_secs_nanos(1_600_000_000, 0));
    assert_eq!(read.binding, vec![0x01, 0x02, 0xfe, 0xff]);
}

#[test]
fn a_submitter_record_written_by_a_newer_release_is_read_and_its_unknown_key_skipped() {
    // The wire form is a map: a key this release does not know is skipped, so a job written by a newer
    // server still resumes. Written here the way the codec writes it.
    let mut bytes = msgp::append_map_header(Vec::new(), 3);
    bytes = msgp::append_string(bytes, "ak");
    bytes = msgp::append_string(bytes, "jobsubmitter");
    bytes = msgp::append_string(bytes, "future");
    bytes = msgp::append_string(bytes, "written elsewhere");
    bytes = msgp::append_string(bytes, "pu");
    bytes = msgp::append_string(bytes, "admin");
    let mut read = BatchJobSubmitter::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(read.access_key, "jobsubmitter");
    assert_eq!(read.parent_user, "admin");
    assert!(read.binding.is_empty(), "a field the record does not carry stays at its default");
}

#[test]
fn a_batch_job_request_of_every_kind_is_marshaled_and_read_back() {
    let job = BatchJobRequest {
        id: "01JDQ0EXAMPLE".to_string(),
        user: "admin".to_string(),
        started: Timestamp::from_secs_nanos(1_700_000_000, 0),
        replicate: Some(replicate_job()),
        key_rotate: Some(key_rotate_job()),
        expire: Some(expire_job()),
        submitter: Some(std::sync::Arc::new(submitter())),
        ..Default::default()
    };
    let bytes = job.marshal_msg(Vec::new()).unwrap();
    let mut read = BatchJobRequest::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());

    assert_eq!(read.id, "01JDQ0EXAMPLE");
    assert_eq!(read.user, "admin");
    assert_eq!(read.started, Timestamp::from_secs_nanos(1_700_000_000, 0));
    assert_eq!(read.replicate.as_ref().unwrap().target.bucket, "target-bucket");
    assert_eq!(read.key_rotate.as_ref().unwrap().encryption.key, "alias/rotate");
    assert_eq!(read.expire.as_ref().unwrap().rules.len(), 2);
    let submitter = read.submitter.as_ref().expect("the submitter binding is persisted with the job");
    assert_eq!(submitter.access_key, "jobsubmitter");
    assert_eq!(submitter.binding, vec![0x01, 0x02, 0xfe, 0xff]);
}

#[test]
fn a_batch_job_request_without_a_job_kind_reads_back_without_one() {
    let job = BatchJobRequest { id: "01JDQ0EXAMPLE".to_string(), user: "admin".to_string(), ..Default::default() };
    let bytes = job.marshal_msg(Vec::new()).unwrap();
    let mut read = BatchJobRequest::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(read.id, "01JDQ0EXAMPLE");
    assert!(read.replicate.is_none() && read.key_rotate.is_none() && read.expire.is_none());
    assert!(read.submitter.is_none(), "a job queued by an earlier release has no binding");
}

#[test]
fn a_damaged_batch_job_record_is_refused_with_the_field_it_stopped_in() {
    let bytes = replicate_job().marshal_msg(Vec::new()).unwrap();
    let mut read = BatchJobReplicateV1::default();
    let error = read.unmarshal_msg(&bytes[..bytes.len() / 2]).unwrap_err();
    assert!(error.to_string().contains(" at "), "the load says which field was being read: {error}");
}

#[test]
fn a_batch_job_prefix_is_marshaled_as_an_array_and_read_back() {
    let prefix = BatchJobPrefix(vec!["a/".to_string(), "b/c/".to_string()]);
    let bytes = prefix.marshal_msg(Vec::new()).unwrap();
    let mut read = BatchJobPrefix::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(read.prefixes(), vec!["a/".to_string(), "b/c/".to_string()]);
}

#[test]
fn a_batch_job_prefix_reads_from_one_string_or_a_list_of_them() {
    let one: BatchJobPrefix = serde_json::from_str(r#""spark/""#).unwrap();
    assert_eq!(one.prefixes(), vec!["spark/".to_string()]);
    let many: BatchJobPrefix = serde_json::from_str(r#"["spark/","logs/"]"#).unwrap();
    assert_eq!(many.prefixes(), vec!["spark/".to_string(), "logs/".to_string()]);
}

#[test]
fn a_replicate_resource_type_is_only_valid_when_it_is_known() {
    assert!(batch_job_replicate_resource_remote().ensure_valid().is_ok());
    assert!(BATCH_JOB_REPLICATE_RESOURCE_S3.ensure_valid().is_ok());
    assert!(BatchJobReplicateResourceType(Cow::Borrowed("swift")).ensure_valid().is_err());
    assert!(batch_job_replicate_resource_remote().is_srv());
    assert!(!BATCH_JOB_REPLICATE_RESOURCE_S3.is_srv());
}

#[test]
fn every_part_of_a_replicate_job_marshaled_on_its_own_reads_back() {
    let job = replicate_job();

    let bytes = job.source.creds.marshal_msg(Vec::new()).expect("the credentials are a record of their own");
    let mut creds = BatchJobReplicateCredentials::default();
    assert!(creds.unmarshal_msg(&bytes).expect("the record of the credentials is read back").is_empty(), "the whole record must be consumed");
    assert_eq!((creds.access_key.as_str(), creds.secret_key.as_str(), creds.session_token.as_str()), ("s3literoot", "s3literoot", "session-token"), "a credential record keeps all three parts");

    let bytes = job.target.marshal_msg(Vec::new()).expect("the target is a record of its own");
    let mut target = BatchJobReplicateTarget::default();
    assert!(target.unmarshal_msg(&bytes).expect("the record of the target is read back").is_empty(), "the whole record must be consumed");
    assert_eq!(target.type_, BATCH_JOB_REPLICATE_RESOURCE_S3, "the kind of the far end is kept");
    assert_eq!((target.bucket.as_str(), target.prefix.as_str(), target.endpoint.as_str(), target.path.as_str()), ("target-bucket", "in/", "https://s3.example.com", "auto"), "the target is read back with everything the job said about it");
    assert_eq!(target.creds.access_key, "AKIAEXAMPLE", "the credentials travel inside the record of the side they belong to");

    let bytes = job.source.marshal_msg(Vec::new()).expect("the source is a record of its own");
    let mut source = BatchJobReplicateSource::default();
    assert!(source.unmarshal_msg(&bytes).expect("the record of the source is read back").is_empty(), "the whole record must be consumed");
    assert_eq!(source.type_, batch_job_replicate_resource_remote(), "the kind of the source is kept");
    assert_eq!(source.prefix.prefixes(), vec!["spark/".to_string(), "logs/".to_string()], "a source may name several prefixes");
    assert_eq!((source.snowball.batch, source.snowball.compress), (Some(100), Some(true)), "the snowball options of the source are kept with it");

    let bytes = job.flags.marshal_msg(Vec::new()).expect("the flags are a record of their own");
    let mut flags = BatchJobReplicateFlags::default();
    assert!(flags.unmarshal_msg(&bytes).expect("the record of the flags is read back").is_empty(), "the whole record must be consumed");
    assert_eq!((flags.retry.attempts, flags.retry.delay), (3, 250_000_000), "what the job retries and how long it waits");
    assert_eq!(flags.filter.tags[0].value, "pick*", "the filter of the job is kept with it");
    assert_eq!(flags.notify.token, "Bearer token", "the token of the notification endpoint is kept with it");

    let bytes = job.flags.filter.marshal_msg(Vec::new()).expect("the filter of a job is a record of its own");
    let mut filter = BatchReplicateFilter::default();
    assert!(filter.unmarshal_msg(&bytes).expect("the record of the filter is read back").is_empty(), "the whole record must be consumed");
    assert_eq!((filter.newer_than.0, filter.older_than.0), (Duration::from_secs(60), Duration::from_secs(3_600)), "the age window of the filter is kept");
    assert_eq!((filter.created_after, filter.created_before), (Timestamp::from_secs_nanos(1_700_000_000, 0), Timestamp::from_secs_nanos(1_800_000_000, 0)), "the creation window of the filter is kept");
    assert_eq!((filter.tags[0].key.as_str(), filter.tags[0].value.as_str()), ("name", "pick*"), "a tag the filter selects on is kept with it");
    assert_eq!((filter.metadata[0].key.as_str(), filter.metadata[0].value.as_str()), ("content-type", "image/*"), "a metadata entry the filter selects on is kept with it");
}

// --- a rule record written on its own, the way a job record writes its rules ---

#[test]
fn an_expire_rule_marshaled_on_its_own_reads_back_with_every_filter() {
    let rule = BatchJobExpireFilter {
        older_than: xtime::Duration(Duration::from_secs(30 * 24 * 3_600)),
        created_before: Some(Timestamp::from_secs_nanos(1_700_000_000, 0)),
        tags: vec![BatchJobKV { key: "archive".to_string(), value: "yes".to_string(), ..Default::default() }],
        metadata: vec![BatchJobKV { key: "content-type".to_string(), value: "text/plain".to_string(), ..Default::default() }],
        size: serde_json::from_str(r#"{"greaterThan":"1000B","lessThan":"5000B"}"#).expect("a size window of a rule"),
        type_: "object".to_string(),
        name: "small-texts".to_string(),
        purge: BatchJobExpirePurge { retain_versions: 2, ..Default::default() },
        ..Default::default()
    };

    let bytes = rule.marshal_msg(Vec::new()).expect("a rule record encodes without failing");
    let mut read = BatchJobExpireFilter::default();
    assert!(read.unmarshal_msg(&bytes).expect("the record is complete").is_empty(), "the whole record was consumed");
    assert_eq!(read.older_than.0, Duration::from_secs(30 * 24 * 3_600), "the age a version must reach is kept");
    assert_eq!(read.created_before, Some(Timestamp::from_secs_nanos(1_700_000_000, 0)), "the cut-off date is kept");
    assert_eq!(read.tags.len(), 1);
    assert_eq!(read.tags[0].key, "archive");
    assert_eq!(read.metadata[0].value, "text/plain");
    assert!(read.size.in_range(2_000) && !read.size.in_range(10) && !read.size.in_range(9_000), "the size window of the rule reads back");
    assert_eq!((read.type_.as_str(), read.name.as_str()), ("object", "small-texts"), "the kind and the name of the rule are kept");
    assert_eq!(read.purge.retain_versions, 2, "the rule keeps how many versions it leaves");
}

#[test]
fn a_purge_rule_marshaled_on_its_own_keeps_the_versions_it_retains() {
    let purge = BatchJobExpirePurge { retain_versions: 3, ..Default::default() };

    let bytes = purge.marshal_msg(Vec::new()).expect("a purge record encodes without failing");
    let mut read = BatchJobExpirePurge::default();
    assert!(read.unmarshal_msg(&bytes).expect("the record is complete").is_empty(), "the whole record was consumed");
    assert_eq!(read.retain_versions, 3, "the number of versions a purge leaves behind is the whole content of the record");
}
