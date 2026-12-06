use super::*;
use crate::cmd::{AppState, ObjectInfo, RESERVED_METADATA_PREFIX_LOWER, TAGGING_TIMESTAMP};
use crate::internal::hash;
use crate::internal::http as xhttp;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::collections::HashMap;

struct RetentionReply;

#[async_trait::async_trait]
impl s3lite_kernel::domain::kernel::roundtrip::RoundTripper for RetentionReply {
    async fn round_trip_streaming(&self, request: ::http::Request<s3lite_kernel::domain::kernel::roundtrip::ReqBody>)
        -> anyhow::Result<::http::Response<s3lite_kernel::domain::kernel::roundtrip::ReqBody>>
    {
        use s3lite_kernel::domain::kernel::roundtrip::full_body;
        assert_eq!(request.method(), ::http::Method::GET);
        assert_eq!(request.uri().path(), "/archive/report.txt");
        let query = request.uri().query().unwrap();
        assert!(query.contains("retention"));
        assert!(query.contains("versionId=cafe00e1-53d2-49ca-ae54-52d45e64bc00"));
        Ok(::http::Response::new(full_body(bytes::Bytes::from_static(
            b"<Retention><Mode>COMPLIANCE</Mode><RetainUntilDate>2026-12-30T12:00:00Z</RetainUntilDate></Retention>",
        ))))
    }
}

#[tokio::test]
async fn a_replication_target_reads_retention_for_the_named_remote_version() {
    use s3lite_kernel::domain::kernel::roundtrip::RoundTripper;
    use s3lite_s3client as s3c;
    use std::sync::Arc;

    let target = TargetClient {
        client: s3c::new("west.example.test", s3c::Options {
            transport: Some(Arc::new(RetentionReply) as Arc<dyn RoundTripper>),
            bucket_lookup: s3c::BUCKET_LOOKUP_PATH,
            region: "us-east-1".into(),
            max_retries: s3c::NO_RETRIES,
            ..Default::default()
        }).unwrap(),
        health_check_duration: std::time::Duration::from_secs(60),
        bucket: "archive".into(),
        replicate_sync: false,
        storage_class: "STANDARD".into(),
        disable_proxy: false,
        arn: "arn:s3lite:replication:west::archive".into(),
        reset_id: String::new(),
        endpoint: "west.example.test".into(),
        secure: false,
    };
    assert_eq!(target.endpoint_url().host, "west.example.test");
    let (mode, until) = ObjectRetentionGetter::get_object_retention(
        &target, &Ctx::background(), "archive", "report.txt", "cafe00e1-53d2-49ca-ae54-52d45e64bc00",
    ).await.unwrap();
    assert_eq!(mode.unwrap().0, "COMPLIANCE");
    assert_eq!(until, Some(Timestamp::parse_rfc3339("2026-12-30T12:00:00Z").unwrap()));
}

#[tokio::test]
async fn replica_metadata_keeps_composite_and_single_object_checksums_without_a_multipart_full_object_header() {
    let app = AppState::new();
    let host = app.host_ports();
    for (algorithm, multipart) in [(hash::CHECKSUM_CRC32_C, false), (hash::CHECKSUM_CRC32_C, true), (hash::CHECKSUM_SHA256, true)] {
        let checksum_type = if multipart { algorithm | hash::CHECKSUM_MULTIPART } else { algorithm };
        let mut checksum = hash::new_checksum_from_data(checksum_type, b"batch archive").unwrap();
        checksum.want_parts = if multipart { 2 } else { 0 };
        let source = ObjectInfo { checksum: checksum.append_to(Vec::new(), None), ..Default::default() };

        let (metadata, from_parts) = get_crc_meta(host, &source, 0, None).await;
        assert_eq!(from_parts, multipart);
        assert!(!metadata.contains_key(xhttp::AMZ_CHECKSUM_TYPE));
        assert_eq!(metadata[xhttp::AMZ_CHECKSUM_ALGO], algorithm.string());
        let expected = if multipart { format!("{}-2", checksum.encoded) } else { checksum.encoded };
        assert_eq!(metadata[&algorithm.key()], expected);
    }
}

#[tokio::test]
async fn replication_metadata_preserves_full_object_crc_and_multipart_status() {
    let app = Box::leak(Box::new(AppState::new()));
    let host = app.host_ports();
    let parts = [b"first record\n".as_slice(), b"second record\n".as_slice()];
    let checksums = parts
        .iter()
        .flat_map(|data| hash::new_checksum_from_data(hash::CHECKSUM_CRC32_C, data).unwrap().raw)
        .collect::<Vec<_>>();
    let kind = hash::CHECKSUM_CRC32_C
        | hash::CHECKSUM_MULTIPART
        | hash::CHECKSUM_INCLUDES_MULTIPART
        | hash::CHECKSUM_FULL_OBJECT;
    let mut checksum = hash::new_checksum_from_data(kind, &parts.concat()).unwrap();
    checksum.want_parts = 2;
    let stored = checksum.append_to(Vec::new(), Some(&checksums));
    let source = ObjectInfo {
        checksum: stored,
        bucket: "records".into(),
        name: "weekly.log".into(),
        ..Default::default()
    };

    let (metadata, multipart) = get_crc_meta(host, &source, 0, None).await;
    assert!(multipart);
    assert_eq!(metadata[xhttp::AMZ_CHECKSUM_ALGO], "CRC32C");
    assert_eq!(metadata[&hash::CHECKSUM_CRC32_C.key()], checksum.encoded);
    assert_eq!(metadata[xhttp::AMZ_CHECKSUM_TYPE], xhttp::AMZ_CHECKSUM_TYPE_FULL_OBJECT);
    let (absent, multipart) = get_crc_meta(host, &ObjectInfo::default(), 0, None).await;
    assert!(absent.is_empty());
    assert!(!multipart);
}

#[tokio::test]
async fn replica_upload_options_keep_user_tags_content_headers_and_the_source_version() {
    let app = Box::leak(Box::new(AppState::new()));
    let host = app.host_ports();
    let modified = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let source = ObjectInfo {
        bucket: "records".into(),
        name: "weekly.log".into(),
        version_id: "bd27ca12-989f-4765-8fc6-8fc93a052a62".into(),
        mod_time: modified,
        e_tag: "cafe00e153d219cae5452d45e64bc000".into(),
        content_type: "text/plain".into(),
        user_tags: "frequency=weekly".into(),
        storage_class: "STANDARD".into(),
        user_defined: HashMap::from([
            ("Cache-Control".into(), "max-age=3600".into()),
            ("Content-Language".into(), "en".into()),
            ("X-Amz-Meta-Audit-File".into(), "records".into()),
        ]),
        ..Default::default()
    };
    let (opts, multipart) = put_replication_opts(host, &Ctx::background(), "REDUCED_REDUNDANCY", &source)
        .await
        .unwrap();
    assert!(!multipart);
    assert_eq!(opts.storage_class, "REDUCED_REDUNDANCY");
    assert_eq!(opts.content_type, "text/plain");
    assert_eq!(opts.cache_control, "max-age=3600");
    assert_eq!(opts.content_language, "en");
    assert_eq!(opts.user_tags["frequency"], "weekly");
    assert_eq!(opts.user_metadata["X-Amz-Meta-Audit-File"], "records");
    assert!(opts.internal.replication_request);
    assert_eq!(opts.internal.source_version_id, source.version_id);
    assert_eq!(opts.internal.source_m_time, modified);
    assert_eq!(opts.internal.tagging_timestamp, modified);
}

#[tokio::test]
async fn a_replica_keeps_the_recorded_time_of_a_tag_removal() {
    let app = Box::leak(Box::new(AppState::new()));
    let at = "2026-11-30T08:34:12Z";
    let source = ObjectInfo {
        bucket: "records".into(),
        name: "weekly.log".into(),
        user_defined: HashMap::from([(format!("{RESERVED_METADATA_PREFIX_LOWER}{TAGGING_TIMESTAMP}"), at.into())]),
        ..Default::default()
    };
    let (opts, _) = put_replication_opts(app.host_ports(), &Ctx::background(), "", &source).await.unwrap();
    assert!(opts.user_tags.is_empty());
    assert_eq!(opts.internal.tagging_timestamp, Timestamp::parse_rfc3339(at).unwrap());
}
