use super::*;

fn head_with(headers: &[(&str, &str)]) -> ReqHead {
    let mut map = ::http::HeaderMap::new();
    for (name, value) in headers {
        map.insert(::http::HeaderName::from_bytes(name.as_bytes()).unwrap(), value.parse().unwrap());
    }
    ReqHead::new(&::http::Method::PUT, &"/bucket/key".parse::<::http::Uri>().unwrap(), &map, "10.0.0.1:1234", false)
}

#[test]
fn a_request_has_a_checksum_when_its_content_md5_decodes_or_a_checksum_header_parses() {
    assert!(validate_length_and_checksum(&head_with(&[("content-md5", "1B2M2Y8AsgTpgAmY7PhCfg==")])));
    assert!(!validate_length_and_checksum(&head_with(&[("content-md5", "%%% not base64")])));
    assert!(validate_length_and_checksum(&head_with(&[("x-amz-checksum-crc32", "AAAAAA==")])));
    assert!(!validate_length_and_checksum(&head_with(&[])), "no checksum at all");
    assert!(!validate_length_and_checksum(&head_with(&[("x-amz-checksum-crc32", "%%% not base64")])), "a checksum that does not parse");
}

#[tokio::test]
async fn the_lookup_of_the_node_asks_the_dns_cache() {
    let lookup = global_dns_cache_lookup_host().expect("a lookup");
    assert!(lookup(tokio_util::sync::CancellationToken::new(), "localhost".to_string()).await.is_ok());
}

// --- the object layer error that the s3 error response of a remote becomes ---

/// The s3 error response of a remote: its code decides the object layer error, its status the http reply.
fn resp(code: &str, status_code: i32) -> Error {
    anyhow::Error::new(s3c::ErrorResponse { code: code.to_string(), message: format!("{code} by the remote"), status_code, ..Default::default() })
}

/// The object layer error the response of a remote converts to; panics when the mapping would keep it.
fn object_err(code: &str, status_code: i32, parameters: &[&str]) -> Error {
    resp_to_object_error(&resp(code, status_code), parameters).expect("a code of the three tables converts")
}

#[test]
fn a_host_that_is_down_is_a_down_backend_before_any_code_is_read() {
    let down = anyhow::Error::new(std::io::Error::new(std::io::ErrorKind::ConnectionRefused, "connection refused by the peer"));
    let converted = resp_to_object_error(&down, &["bucket", "key", "v1"]).expect("a host that is down is always interpreted");
    let backend = s3lite_errkit::find::<_, BackendDown>(&converted).expect("the error of a downed backend");
    assert_eq!(backend.err, down.to_string(), "the text of the network failure is kept as the reason of the outage");

    let refused = anyhow::Error::new(std::io::Error::new(std::io::ErrorKind::ConnectionRefused, "connection refused by the peer"));
    let owned = error_resp_to_object_error(refused, &[]);
    assert!(s3lite_errkit::find::<_, BackendDown>(&owned).is_some(), "the variant that owns the error converts the same way");
}

#[test]
fn an_error_that_carries_no_s3_response_is_kept_as_it_is() {
    let kept = anyhow!("the drive went away while reading");
    assert!(resp_to_object_error(&kept, &["bucket"]).is_none(), "an error without an s3 status code is not interpreted");

    let other = anyhow!("the drive went away while reading");
    assert_eq!(error_resp_to_object_error(other, &["bucket"]).to_string(), kept.to_string(), "the caller gets its own error back");

    let view = object_err_view(&kept, &["bucket"]);
    assert!(matches!(view, ObjectErrView::Kept(_)), "the view of a kept error names the error it borrows");
    assert_eq!(view.to_string(), kept.to_string(), "the view derefs to the error the caller keeps");
}

#[test]
fn a_method_the_server_does_not_implement_becomes_the_request_error_of_the_named_resource() {
    let converted = object_err("MethodNotAllowed", 405, &["bucket", "key"]);
    assert_eq!(converted.to_string(), "Method not allowed: bucket/key", "the bucket and the key of the request name the resource of the error");

    let kept = resp("MethodNotAllowed", 405);
    let view = object_err_view(&kept, &["bucket", "key"]);
    assert!(matches!(view, ObjectErrView::Converted(_)), "the view holds the converted error while the caller keeps its own");
    assert_eq!(view.to_string(), converted.to_string());
}

#[test]
fn the_quorum_codes_of_a_write_and_a_read_become_the_quorum_errors_of_the_object() {
    let write = object_err("SlowDownWrite", 503, &["bucket", "key"]);
    let quorum = s3lite_errkit::find::<_, InsufficientWriteQuorum>(&write).expect("a write that cannot reach the quorum");
    assert_eq!((quorum.bucket.as_str(), quorum.object.as_str()), ("bucket", "key"), "the quorum error names the object the write failed for");

    let read = object_err("SlowDownRead", 503, &["bucket", "key"]);
    let quorum = s3lite_errkit::find::<_, InsufficientReadQuorum>(&read).expect("a read that cannot reach the quorum");
    assert_eq!((quorum.bucket.as_str(), quorum.object.as_str()), ("bucket", "key"));

    let precondition = object_err("PreconditionFailed", 412, &[]);
    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&precondition).is_some(), "a failed precondition is the object error of the same name");

    let range = object_err("InvalidRange", 416, &[]);
    assert!(s3lite_errkit::find::<_, InvalidRange>(&range).is_some(), "an unsatisfiable range is the object error of the same name");
}

#[test]
fn the_codes_of_a_bucket_become_the_errors_of_that_bucket() {
    let owned = object_err("BucketAlreadyOwnedByYou", 409, &["bucket"]);
    assert!(s3lite_errkit::find::<_, BucketAlreadyOwnedByYou>(&owned).is_some());

    let not_empty = object_err("BucketNotEmpty", 409, &["bucket"]);
    assert!(s3lite_errkit::find::<_, BucketNotEmpty>(&not_empty).is_some());

    let policy = object_err("NoSuchBucketPolicy", 404, &["bucket"]);
    assert!(s3lite_errkit::find::<_, BucketPolicyNotFound>(&policy).is_some(), "the missing policy of a bucket is its own object error");

    let lifecycle = object_err("NoSuchLifecycleConfiguration", 404, &["bucket"]);
    assert!(s3lite_errkit::find::<_, BucketLifecycleNotFound>(&lifecycle).is_some());

    let name = object_err("InvalidBucketName", 400, &["bucket"]);
    let invalid = s3lite_errkit::find::<_, BucketNameInvalid>(&name).expect("an invalid bucket name keeps the name it was given");
    assert_eq!(invalid.bucket, "bucket");

    let missing = object_err("NoSuchBucket", 404, &["bucket"]);
    let gone = s3lite_errkit::find::<_, BucketNotFound>(&missing).expect("a missing bucket keeps the name it was given");
    assert_eq!(gone.bucket, "bucket");
}

#[test]
fn the_codes_of_an_object_become_the_errors_of_that_object() {
    let part = object_err("InvalidPart", 400, &["bucket", "key"]);
    assert!(s3lite_errkit::find::<_, InvalidPart>(&part).is_some());

    let denied = object_err("AccessDenied", 403, &["bucket", "key"]);
    let prefix = s3lite_errkit::find::<_, PrefixAccessDenied>(&denied).expect("a denied prefix names what was denied");
    assert_eq!((prefix.bucket.as_str(), prefix.object.as_str()), ("bucket", "key"));

    let name = object_err("XS3liteInvalidObjectName", 400, &["bucket", "key"]);
    assert!(s3lite_errkit::find::<_, ObjectNameInvalid>(&name).is_some());

    let sha = object_err("XAmzContentSHA256Mismatch", 400, &["bucket", "key"]);
    assert!(s3lite_errkit::find::<_, hash::SHA256Mismatch>(&sha).is_some(), "a body whose sha256 does not match is the hash error of the reader");

    let upload = object_err("NoSuchUpload", 404, &["bucket", "key"]);
    assert!(s3lite_errkit::find::<_, InvalidUploadID>(&upload).is_some(), "an upload that is gone is an invalid upload id for the object layer");

    let small = object_err("EntityTooSmall", 400, &["bucket", "key"]);
    assert!(s3lite_errkit::find::<_, PartTooSmall>(&small).is_some());

    let replication = object_err("ReplicationPermissionCheck", 403, &["bucket", "key"]);
    assert!(s3lite_errkit::find::<_, ReplicationPermissionCheck>(&replication).is_some());
}

#[test]
fn a_missing_object_is_the_bucket_when_the_request_named_no_key() {
    let no_key = object_err("NoSuchKey", 404, &["bucket"]);
    let missing_bucket = s3lite_errkit::find::<_, BucketNotFound>(&no_key).expect("a request that named no key asked for a bucket");
    assert_eq!(missing_bucket.bucket, "bucket");

    let key = object_err("NoSuchKey", 404, &["bucket", "key", "v1"]);
    let missing_object = s3lite_errkit::find::<_, ObjectNotFound>(&key).expect("a request that named a key asked for an object");
    assert_eq!((missing_object.bucket.as_str(), missing_object.object.as_str(), missing_object.version_id.as_str()), ("bucket", "key", ""), "a missing key names no version, whatever the request carried");

    let version = object_err("NoSuchVersion", 404, &["bucket", "key", "v1"]);
    let missing_version = s3lite_errkit::find::<_, ObjectNotFound>(&version).expect("a request that named a version asked for that version");
    assert_eq!((missing_version.object.as_str(), missing_version.version_id.as_str()), ("key", "v1"), "a missing version names the version that is gone");

    let version_of_nothing = not_found_resp_err("NoSuchVersion", "bucket", "", "v1");
    assert!(s3lite_errkit::find::<_, BucketNotFound>(&version_of_nothing).is_some(), "without a key the version of nothing is still a missing bucket");
}

#[test]
fn a_code_that_is_in_none_of_the_three_tables_is_kept() {
    let remote = resp("SomeCodeOfARemote", 500);
    assert!(resp_to_object_error(&remote, &["bucket", "key", "v1"]).is_none(), "a code no rule knows is not turned into an object layer error");
}

#[test]
fn an_error_is_of_the_list_only_when_one_of_its_matchers_holds_it_exactly() {
    let matchers = s3lite_errkit::as_matchers(&[RequestError::SignatureMismatch][..]);
    let mismatch = anyhow::Error::new(RequestError::SignatureMismatch);
    assert!(is_err(&mismatch, &matchers), "the error of the list is found in the chain");
    assert!(is_err_ignored(&mismatch, &matchers), "the same answer under the name of the ignored list");

    let other = anyhow::Error::new(RequestError::InvalidArgument);
    assert!(!is_err(&other, &matchers), "another variant of the same enum is not the error of the list");
    assert!(!is_err(&mismatch, &[]), "an empty list holds nothing to match");
}

#[test]
fn a_name_with_a_space_at_either_end_is_not_the_name_the_request_meant() {
    assert!(has_space_be(" key"), "a space at the start of the name");
    assert!(has_space_be("key "), "a space at the end of the name");
    assert!(has_space_be("   "), "a name of only spaces");
    assert!(!has_space_be("key"), "a name without a space is left alone");
    assert!(!has_space_be(""), "an empty name has no space to trim");
}

#[test]
fn the_metadata_of_a_reply_is_a_copy_the_caller_can_change() {
    let source = HashMap::from([("x-amz-meta-a".to_string(), "1".to_string()), ("x-amz-meta-b".to_string(), "2".to_string())]);
    let copy = clone_mss(&source);
    assert_eq!(copy, source, "the copy holds the same entries as the source");
    assert!(clone_mss(&HashMap::new()).is_empty(), "an empty map of metadata is cloned as an empty map, never as a missing one");
}

#[test]
fn the_parse_error_of_a_uuid_names_its_length_or_its_prefix() {
    let uuid = "00000000-0000-0000-0000-000000000000";
    assert_eq!(wire_uuid_parse_err(uuid), "invalid UUID format", "36 characters are the shape google/uuid expects");
    assert_eq!(wire_uuid_parse_err(&format!("{{{uuid}}}")), "invalid UUID format", "38 characters are the same shape between braces");
    assert_eq!(wire_uuid_parse_err(&uuid.replace('-', "")), "invalid UUID format", "32 characters are the shape without hyphens");
    assert_eq!(wire_uuid_parse_err(&format!("urn:uuid:{uuid}")), "invalid UUID format", "45 characters whose first nine are the urn prefix are the urn shape");
    assert_eq!(wire_uuid_parse_err(&format!("URN:UUID:{uuid}")), "invalid UUID format", "the urn prefix is matched without regard to case");
    assert_eq!(wire_uuid_parse_err(&format!("uuid:abcd{uuid}")), "invalid urn prefix: \"uuid:abcd\"", "45 characters with another prefix report that prefix");
    let broken = format!("12345678\u{e9}{}", "0".repeat(35));
    assert_eq!(wire_uuid_parse_err(&broken), format!("invalid urn prefix: {broken:?}"), "45 bytes whose ninth byte falls inside a character cannot be cut at nine, so the whole text is reported");
    assert_eq!(wire_uuid_parse_err("abc"), "invalid UUID length: 3", "any other length is reported as a length");
}

#[test]
fn the_size_of_an_object_and_of_a_part_are_checked_against_the_global_limits() {
    assert!(!is_max_object_size(GLOBAL_MAX_OBJECT_SIZE), "the limit itself is still allowed");
    assert!(is_max_object_size(GLOBAL_MAX_OBJECT_SIZE + 1), "one byte over the limit is an object the server cannot store");
    assert!(is_min_allowed_part_size(GLOBAL_MIN_PART_SIZE), "the smallest allowed part size is allowed");
    assert!(!is_min_allowed_part_size(GLOBAL_MIN_PART_SIZE - 1), "a part one byte below it is refused");
}

#[test]
fn a_path_is_a_file_only_when_it_names_one() {
    let exe = std::env::current_exe().expect("the binary of this test is a file on disk");
    assert!(is_file(&exe.to_string_lossy()), "the binary that runs this test is a file");
    assert!(!is_file(&std::env::current_dir().expect("the test runs in a directory").to_string_lossy()), "a directory is not a file");
    assert!(!is_file("/this/path/is/not/here"), "a path that does not exist is not a file either");
}

#[test]
fn the_connection_settings_every_transport_starts_from_come_from_the_state_of_the_node() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let options = app.host_ports().options.tcp_options();
    let settings = conn_settings_of(app.host_ports());
    assert!(settings.lookup_host.is_some(), "the transport of the node resolves names through the dns cache of the node");
    assert!(settings.root_c_as.is_none(), "a node that trusts no extra root certificate has no trust store to give a transport");
    assert_eq!(settings.tcp_options.user_timeout, options.user_timeout, "the tcp options of a transport are the ones the node was started with");
    assert_eq!((settings.tcp_options.send_buf_size, settings.tcp_options.recv_buf_size), (options.send_buf_size, options.recv_buf_size));
    assert_eq!(settings.tcp_options.no_delay, options.no_delay);
    assert_eq!(settings.tcp_options.interface, options.interface);
    assert_eq!(settings.tcp_options.idle_timeout, options.idle_timeout);
}

#[test]
fn the_transport_of_a_peer_connection_is_built_once_and_shared_by_every_call() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let make = new_internode_http_transport(app.host_ports(), 8);
    let first = make();
    let second = make();
    assert!(Arc::ptr_eq(&first, &second), "every call of the factory gets the same transport, so the connections it pools are shared");
}
