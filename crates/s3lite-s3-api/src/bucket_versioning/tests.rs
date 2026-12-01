use super::*;
use crate::s3::Adapter;
use s3s::S3 as _;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, headers, request_with_metadata};
use s3lite_services::internal::bucket::object::lock as objectlock;
use s3lite_services::internal::bucket::replication;
use s3lite_types::cmd::BucketInfo;
use s3s::S3ErrorCode;
use std::sync::Arc;

/// A configuration with two excluded prefixes and the folder exclusion, as a client sends it.
fn configuration_with_exclusions() -> VersioningConfiguration {
    VersioningConfiguration {
        status: Some(BucketVersioningStatus::from_static(BucketVersioningStatus::ENABLED)),
        excluded_prefixes: Some(vec![
            ExcludedPrefixDto { prefix: Some("tmp/".into()) },
            ExcludedPrefixDto { prefix: Some("cache/".into()) },
        ]),
        exclude_folders: Some(true),
        ..Default::default()
    }
}

#[test]
fn excluded_prefixes_and_folders_are_parsed_from_the_dto() {
    let parsed = parse(&configuration_with_exclusions()).unwrap();
    assert_eq!(parsed.status, "Enabled");
    assert!(parsed.exclude_folders);
    assert_eq!(
        parsed.excluded_prefixes.iter().map(|excluded| excluded.prefix.as_str()).collect::<Vec<_>>(),
        ["tmp/", "cache/"]
    );
    assert!(!parsed.prefix_enabled("tmp/a"), "an excluded prefix is not versioned");
}

#[test]
fn excluded_prefixes_go_back_into_the_dto() {
    let dto = configuration_with_exclusions();
    let parsed = parse(&dto).unwrap();
    assert_eq!(excluded_prefixes_dto(&parsed.excluded_prefixes), dto.excluded_prefixes);
    assert_eq!(excluded_prefixes_dto(&[]), None);
}

#[test]
fn the_document_carries_declaration_status_folders_and_prefixes() {
    let document = String::from_utf8(versioning_document(&configuration_with_exclusions())).unwrap();
    assert!(document.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"), "{document}");
    assert!(document.contains("<ExcludeFolders>true</ExcludeFolders>"), "{document}");
    assert!(document.contains("<ExcludedPrefixes><Prefix>tmp/</Prefix></ExcludedPrefixes><ExcludedPrefixes><Prefix>cache/</Prefix></ExcludedPrefixes>"), "{document}");
    assert!(document.contains("<Status>Enabled</Status>"), "{document}");
}

#[test]
fn more_than_ten_excluded_prefixes_are_malformed() {
    let dto = VersioningConfiguration {
        status: Some(BucketVersioningStatus::from_static(BucketVersioningStatus::ENABLED)),
        excluded_prefixes: Some((0..11).map(|n| ExcludedPrefixDto { prefix: Some(format!("p{n}/")) }).collect()),
        ..Default::default()
    };
    assert!(parse(&dto).is_err());
}

/// The request of a versioning operation over a process state where the bucket exists and the bucket metadata system
/// answers for the versioning state and the object lock default of the bucket too; the test keeps the double it passed.
fn asked<T>(api: &str, method: http::Method, uri: &str, input: T, meta: ScriptMetadata) -> (S3Request<T>, Arc<ScriptMetadata>) {
    let script = ScriptedObjects { bucket: Some(BucketInfo::default()), ..Default::default() };
    let (request, _objects, meta) = request_with_metadata(api, ("bucket", ""), method, uri, headers(&[]), input, script, ScriptPolicy::default(), meta);
    (request, meta)
}

/// The input of a GetBucketVersioning of "bucket".
fn get() -> GetBucketVersioningInput {
    GetBucketVersioningInput { bucket: "bucket".to_string(), expected_bucket_owner: None }
}

/// The input of a PutBucketVersioning over the given configuration.
fn put(configuration: VersioningConfiguration) -> PutBucketVersioningInput {
    PutBucketVersioningInput {
        bucket: "bucket".to_string(),
        checksum_algorithm: None,
        content_md5: None,
        expected_bucket_owner: None,
        mfa: None,
        versioning_configuration: configuration,
    }
}

/// A request configuration carrying only a status.
fn status(value: &'static str) -> VersioningConfiguration {
    VersioningConfiguration { status: Some(BucketVersioningStatus::from_static(value)), ..Default::default() }
}

/// A stored versioning configuration carrying only a status.
fn stored(value: &str) -> Versioning {
    Versioning { status: value.to_string(), ..Default::default() }
}

#[tokio::test]
async fn versioning_cannot_be_suspended_on_a_site_with_replication() {
    use s3lite_services::cmd::{install_site_replication, site_replication_system};

    let (request, metadata) = asked(
        "PutBucketVersioning",
        http::Method::PUT,
        "/bucket?versioning",
        put(status("Suspended")),
        ScriptMetadata { versioning: Some(stored("Enabled")), ..Default::default() },
    );
    let state = crate::ctx::Prepared::of(&request.extensions).state;
    install_site_replication(state);
    *site_replication_system(&state.repl).enabled.write() = true;

    let error = Adapter.put_bucket_versioning(request).await.unwrap_err();

    assert_eq!(error.code().as_str(), "InvalidBucketState");
    assert!(metadata.calls.lock().is_empty());
    assert!(metadata.written.lock().is_empty());
}

#[tokio::test]
async fn a_replicated_object_lock_bucket_accepts_versioning_enabled() {
    use s3lite_services::cmd::{install_site_replication, site_replication_system};

    let config = replication::parse_config(&mut &b"<ReplicationConfiguration><Rule><ID>backup</ID><Status>Enabled</Status>\
        <Priority>1</Priority><Filter><Prefix/></Filter><Destination><Bucket>arn:aws:s3:::backups</Bucket></Destination>\
        </Rule></ReplicationConfiguration>"[..]).unwrap();
    let (request, metadata) = asked(
        "PutBucketVersioning", http::Method::PUT, "/bucket?versioning", put(status("Enabled")),
        ScriptMetadata {
            versioning: Some(stored("Enabled")), replication: Some(config),
            object_lock_retention: Some(objectlock::Retention { lock_enabled: true, ..Default::default() }),
            ..Default::default()
        },
    );
    let state = crate::ctx::Prepared::of(&request.extensions).state;
    install_site_replication(state);
    *site_replication_system(&state.repl).enabled.write() = true;

    Adapter.put_bucket_versioning(request).await.unwrap();

    let writes = metadata.written.lock();
    let [(bucket, name, bytes)] = writes.as_slice() else { panic!("expected one versioning update") };
    assert_eq!(bucket, "bucket");
    assert_eq!(name, BUCKET_VERSIONING_CONFIG);
    let stored = s3lite_services::internal::bucket::versioning::parse_config(&mut bytes.as_slice()).unwrap();
    assert!(stored.enabled());
}

#[test]
fn an_enabled_bucket_is_answered_with_its_status() {
    let meta = ScriptMetadata { versioning: Some(stored("Enabled")), ..Default::default() };
    let (request, meta) = asked("GetBucketVersioning", http::Method::GET, "/bucket?versioning", get(), meta);
    let response = s3lite_rt::block_on(Adapter.get_bucket_versioning(request)).expect("a bucket with a versioning state answers it");
    assert_eq!(response.output.status.as_ref().map(|value| value.as_str()), Some("Enabled"));
    assert!(response.extensions.get::<XmlDocument>().is_none(), "a configuration without exclusions needs no extra document");
    assert_eq!(*meta.calls.lock(), vec!["get_versioning_value".to_string()]);
}

#[tokio::test]
async fn the_exclusions_of_a_configuration_are_answered_as_a_document() {
    use tower::ServiceExt as _;

    let config = Versioning { status: "Enabled".to_string(), excluded_prefixes: vec![ExcludedPrefix { prefix: "tmp/".to_string() }], ..Default::default() };
    let meta = ScriptMetadata { versioning: Some(config), ..Default::default() };
    let (request, _meta) = asked("GetBucketVersioning", http::Method::GET, "/bucket?versioning", get(), meta);
    let state = crate::ctx::Prepared::of(&request.extensions).state;
    let stack = crate::stack::build(state, crate::front::service(state));
    let request = http::Request::get("/bucket?versioning")
        .header("host", "s3.example")
        .body(axum::body::Body::empty())
        .unwrap();

    let (head, body) = stack.oneshot(request).await.unwrap().into_parts();

    assert_eq!(head.status, http::StatusCode::OK);
    let bytes = axum::body::to_bytes(body, 4096).await.unwrap();
    assert_eq!(head.headers["content-length"], bytes.len().to_string());
    let document = String::from_utf8(bytes.to_vec()).expect("the document is XML text");
    assert!(document.contains("<Status>Enabled</Status>"), "{document}");
    assert!(document.contains("<ExcludedPrefixes><Prefix>tmp/</Prefix></ExcludedPrefixes>"), "{document}");
}

#[test]
fn a_bucket_the_object_layer_does_not_know_is_an_internal_error() {
    let (request, _objects, _meta) = request_with_metadata(
        "GetBucketVersioning",
        ("bucket", ""),
        http::Method::GET,
        "/bucket?versioning",
        headers(&[]),
        get(),
        ScriptedObjects::default(),
        ScriptPolicy::default(),
        ScriptMetadata::default(),
    );
    let error = s3lite_rt::block_on(get_bucket_versioning(request)).expect_err("the bucket is not there");
    assert_eq!(error.code(), &S3ErrorCode::InternalError);
}

#[test]
fn a_versioning_system_that_refuses_is_an_internal_error() {
    let meta = ScriptMetadata { fail: Some("the metadata volume is gone".to_string()), ..Default::default() };
    let (request, meta) = asked("GetBucketVersioning", http::Method::GET, "/bucket?versioning", get(), meta);
    let error = s3lite_rt::block_on(get_bucket_versioning(request)).expect_err("the versioning state cannot be read without the metadata system");
    assert_eq!(error.code(), &S3ErrorCode::InternalError);
    assert_eq!(*meta.calls.lock(), vec!["get_versioning_value".to_string()]);
}

#[test]
fn a_configuration_without_a_status_is_malformed() {
    let (request, meta) = asked("PutBucketVersioning", http::Method::PUT, "/bucket?versioning", put(VersioningConfiguration::default()), ScriptMetadata::default());
    let error = s3lite_rt::block_on(Adapter.put_bucket_versioning(request)).expect_err("the status is the whole content of the document");
    assert_eq!(error.code(), from_code(ERR_MALFORMED_XML).code());
    assert!(meta.calls.lock().is_empty(), "the document is parsed before the bucket is asked about");
}

#[test]
fn suspending_with_excluded_prefixes_is_malformed() {
    let dto = VersioningConfiguration {
        status: Some(BucketVersioningStatus::from_static("Suspended")),
        excluded_prefixes: Some(vec![ExcludedPrefixDto { prefix: Some("tmp/".to_string()) }]),
        ..Default::default()
    };
    let (request, meta) = asked("PutBucketVersioning", http::Method::PUT, "/bucket?versioning", put(dto), ScriptMetadata::default());
    let error = s3lite_rt::block_on(put_bucket_versioning(request)).expect_err("an excluded prefix needs a versioned bucket");
    assert_eq!(error.code(), from_code(ERR_MALFORMED_XML).code());
    assert!(meta.written.lock().is_empty());
}

#[test]
fn enabling_versioning_stores_the_configuration() {
    let (request, meta) = asked("PutBucketVersioning", http::Method::PUT, "/bucket?versioning", put(status("Enabled")), ScriptMetadata::default());
    s3lite_rt::block_on(put_bucket_versioning(request)).expect("a plain bucket takes Enabled");
    assert_eq!(
        *meta.calls.lock(),
        [format!("update_and_parse_metadata bucket {BUCKET_VERSIONING_CONFIG}")]
    );
    let written = meta.written.lock();
    assert_eq!(written.len(), 1);
    assert_eq!(written[0].0, "bucket");
    assert_eq!(written[0].1, BUCKET_VERSIONING_CONFIG);
    let document = String::from_utf8(written[0].2.clone()).expect("the stored configuration is XML text");
    assert!(document.contains("<Status>Enabled</Status>"), "{document}");
}

#[test]
fn suspending_is_refused_while_object_lock_is_on_the_bucket() {
    let meta = ScriptMetadata { object_lock_retention: Some(objectlock::Retention { lock_enabled: true, ..Default::default() }), ..Default::default() };
    let (request, meta) = asked("PutBucketVersioning", http::Method::PUT, "/bucket?versioning", put(status("Suspended")), meta);
    let error = s3lite_rt::block_on(put_bucket_versioning(request)).expect_err("objects already under a lock would stop being versioned");
    assert_eq!(error.code(), &S3ErrorCode::InvalidBucketState);
    assert_eq!(error.status_code(), Some(http::StatusCode::BAD_REQUEST));
    assert!(meta.written.lock().is_empty(), "the refused state is not stored");
}

#[test]
fn suspending_is_refused_while_the_bucket_is_replicated() {
    let meta = ScriptMetadata {
        replication: Some(replication::Config::default()),
        object_lock_retention: Some(objectlock::Retention::default()),
        ..Default::default()
    };
    let (request, meta) = asked("PutBucketVersioning", http::Method::PUT, "/bucket?versioning", put(status("Suspended")), meta);
    let error = s3lite_rt::block_on(put_bucket_versioning(request)).expect_err("replication needs the versions of the objects it copies");
    assert_eq!(error.code(), &S3ErrorCode::InvalidBucketState);
    assert!(meta.written.lock().is_empty());
}

#[test]
fn suspending_a_bucket_without_lock_or_replication_is_stored() {
    let meta = ScriptMetadata {
        object_lock_retention: Some(objectlock::Retention::default()),
        replication_missing: true,
        ..Default::default()
    };
    let (request, meta) = asked("PutBucketVersioning", http::Method::PUT, "/bucket?versioning", put(status("Suspended")), meta);
    s3lite_rt::block_on(put_bucket_versioning(request)).expect("a bucket with nothing depending on its versions can be suspended");
    let written = meta.written.lock();
    assert_eq!(written.len(), 1);
    let document = String::from_utf8(written[0].2.clone()).expect("the stored configuration is XML text");
    assert!(document.contains("<Status>Suspended</Status>"), "{document}");
}

#[tokio::test]
async fn suspending_requires_readable_bucket_protection_configuration() {
    use crate::ctx::Prepared;

    for unreadable_lock in [true, false] {
        let (request, metadata) = asked(
            "PutBucketVersioning", http::Method::PUT, "/bucket?versioning", put(status("Suspended")),
            ScriptMetadata {
                object_lock_retention: Some(objectlock::Retention::default()),
                replication_missing: true,
                ..Default::default()
            },
        );
        let state = Prepared::of(&request.extensions).state;
        let unreadable = Arc::new(ScriptMetadata { fail: Some("bucket protection metadata lost read quorum".into()), ..Default::default() });
        if unreadable_lock {
            state.buckets.bucket_object_lock_sys.svc_set(Some(unreadable.clone()));
        } else {
            state.buckets.bucket_metadata_sys.svc_set(Some(unreadable.clone()));
        }

        let error = Adapter.put_bucket_versioning(request).await.unwrap_err();

        assert_eq!(error.code(), &S3ErrorCode::InternalError);
        let required = if unreadable_lock { "get_object_lock_retention" } else { "get_replication_config" };
        assert_eq!(*unreadable.calls.lock(), [required]);
        assert!(metadata.written.lock().is_empty());
        assert!(unreadable.written.lock().is_empty());
    }
}

#[test]
fn a_metadata_system_that_refuses_the_change_is_an_internal_error() {
    let meta = ScriptMetadata { write_fail: Some("the metadata volume is gone".to_string()), ..Default::default() };
    let (request, meta) = asked("PutBucketVersioning", http::Method::PUT, "/bucket?versioning", put(status("Enabled")), meta);
    let error = s3lite_rt::block_on(put_bucket_versioning(request)).expect_err("the new state has to reach the metadata of the bucket");
    assert_eq!(error.code(), &S3ErrorCode::InternalError);
    assert!(meta.written.lock().is_empty());
}
