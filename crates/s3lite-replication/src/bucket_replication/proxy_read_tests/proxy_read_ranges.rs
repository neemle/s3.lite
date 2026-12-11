use super::*;

#[tokio::test]
async fn a_range_that_cannot_be_phrased_as_a_header_skips_the_target_it_was_meant_for() {
    let app = Box::leak(Box::new(AppState::new()));
    with_bucket_configs(app, BucketConfigs::default());
    let (target, wire) = remote(vec![]);
    target_registry(app, target);
    let ctx = Ctx::background();
    let (options, targets) = (ObjectOptions::default(), one_target());
    let range = HTTPRangeSpec { is_suffix_length: false, start: 40, end: 10 };

    let (info, result) = proxy_head_to_replication_target(&app.repl, &request(&ctx, &options, &targets), Some(&range)).await;
    assert!(!result.proxy);
    assert!(result.err.is_none(), "a range this node cannot write down is not a fault of the replica");
    assert!(info.name.is_empty());
    assert!(wire.take_requests().is_empty(), "the replica is never asked with a range that has no end before its start");
}

#[tokio::test]
async fn an_endpoint_the_node_holds_offline_is_not_asked_for_a_proxied_read() {
    let app = Box::leak(Box::new(AppState::new()));
    with_bucket_configs(app, BucketConfigs::default());
    let (target, wire) = remote(Vec::new());
    let registry = target_registry(app, target);
    // The registry learns an endpoint from its first probe; only after that can a failure hold it offline.
    let endpoint = url::Url::parse("https://replica.example.test").expect("a fixed endpoint");
    registry.is_offline(&endpoint);
    tokio::task::yield_now().await;
    registry.mark_offline(&endpoint);

    let ctx = Ctx::background();
    let (options, targets) = (ObjectOptions::default(), one_target());
    let (info, result) = proxy_head_to_replication_target(&app.repl, &request(&ctx, &options, &targets), None).await;
    assert!(!result.proxy, "the only replica is known to be down");
    assert!(result.err.is_none(), "a target that was never asked leaves no error behind: {:?}", result.err);
    assert!(info.name.is_empty());
    assert!(wire.take_requests().is_empty(), "an offline endpoint is not asked for the version");
}


/// The caller's own precondition (If-Match, If-None-Match) is evaluated against the version the
/// replica holds: the head that found the version does not carry the precondition, so the read of
/// the body is the place where it is honoured.
#[tokio::test]
async fn a_caller_whose_precondition_the_version_of_the_replica_does_not_meet_is_never_given_its_body() {
    let app = Box::leak(Box::new(AppState::new()));
    with_bucket_configs(app, BucketConfigs::default());
    let (target, wire) = remote(vec![head_reply(&[])]);
    target_registry(app, target);
    let ctx = Ctx::background();
    let refused: CheckPreconditionFn = Arc::new(|_info: ObjectInfo| Box::pin(async { true }));
    let (options, targets) = (ObjectOptions { check_precond_fn: Some(refused), ..Default::default() }, one_target());

    let (reader, result, error) = proxy_get_to_replication_target(app.host_ports(), &app.repl, &request(&ctx, &options, &targets), None, HeaderMap::new()).await;
    assert!(result.proxy, "the replica does hold the version the caller asked for");
    assert!(reader.is_none(), "the caller may not have this version, so no reader is handed over");
    let error = error.expect("a precondition that does not hold is an answer, not a silent fallback to this node");
    assert!(s3lite_types::cmd::is_err_precondition_failed(&error), "the caller learns it is its own precondition that failed: {error}");

    let requests = wire.take_requests();
    assert_eq!(requests.len(), 1, "the body of a version the caller may not read is never asked for");
    assert_eq!(requests[0].method(), Method::HEAD);
}

/// A target that answers a ranged read without telling the size of the whole object cannot be
/// proxied through: the reader would report the length of the range as the size of the version.
#[tokio::test]
async fn a_replica_that_answers_a_ranged_read_without_the_size_of_the_whole_object_is_not_read_through() {
    let app = Box::leak(Box::new(AppState::new()));
    with_bucket_configs(app, BucketConfigs::default());
    let (target, wire) = remote(vec![
        head_reply(&[("content-range", "bytes 1-3/5")]),
        reply(StatusCode::PARTIAL_CONTENT, &[("content-length", "3"), ("etag", "\"5d41402abc4b2a76b9719d911017c592\"")], "epo"),
    ]);
    target_registry(app, target);
    let ctx = Ctx::background();
    let (options, targets) = (ObjectOptions::default(), one_target());
    let range = HTTPRangeSpec { is_suffix_length: false, start: 1, end: 3 };

    let (reader, result, error) = proxy_get_to_replication_target(app.host_ports(), &app.repl, &request(&ctx, &options, &targets), Some(&range), HeaderMap::new()).await;
    assert!(result.proxy, "the head of the replica did find the range");
    assert!(reader.is_none(), "an answer that does not say how large the object is cannot be turned into a reader");
    let error = error.expect("the unusable answer of the replica is reported instead of a wrong size");
    assert!(error.to_string().contains("Content-Range"), "the missing header is named: {error}");

    let requests = wire.take_requests();
    assert_eq!(requests.len(), 2, "the body was asked for and its answer was rejected");
    assert_eq!(requests[1].headers()["range"], "bytes=1-3");
}
