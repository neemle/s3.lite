use super::*;

#[tokio::test]
async fn a_request_that_was_itself_proxied_is_never_proxied_on_again() {
    let (app, registry) = node(ALLOW_TAGGING);
    let (target, wire) = remote(vec![]);
    registered(&registry, ARN, target);
    let (ctx, head, auth) = caller(app);
    let (opts, targets) = (ObjectOptions { proxy_request: true, ..Default::default() }, bucket_targets(&[ARN]));
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: OBJECT, options: &opts, targets: &targets };

    let (found, result, code) = proxy_get_tagging_to_rep_target(&auth, &request, &head, policy::GET_OBJECT_TAGGING_ACTION).await;
    assert_eq!(code, ERR_NONE);
    assert!(found.is_none(), "the answer of a replica is not fetched a second time");
    assert!(result.err.is_none());

    let (result, code) = proxy_tagging_to_rep_target(&auth, &request, Some(&new_tags()), &head, policy::PUT_OBJECT_TAGGING_ACTION).await;
    assert_eq!(code, ERR_NONE);
    assert!(result.err.is_none(), "the tags are not written to the replica a second time either");

    let opts = ObjectOptions { proxy_header_set: true, ..Default::default() };
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: OBJECT, options: &opts, targets: &targets };
    let (found, _, code) = proxy_get_tagging_to_rep_target(&auth, &request, &head, policy::GET_OBJECT_TAGGING_ACTION).await;
    assert_eq!(code, ERR_NONE);
    assert!(found.is_none());
    assert_eq!(wire.take_requests().len(), 0, "no request at all reached the replica");
}

#[tokio::test]
async fn a_bucket_whose_replicas_are_down_or_may_not_be_proxied_has_no_one_to_ask() {
    let (app, registry) = node(ALLOW_TAGGING);
    let (down, down_wire) = planned(vec![]);
    let endpoint = down.endpoint_url();
    registered(&registry, ARN, down);
    app.repl.bucket_target_sys.is_offline(&endpoint);
    tokio::task::yield_now().await;
    app.repl.bucket_target_sys.mark_offline(&endpoint);
    assert!(app.repl.bucket_target_sys.is_offline(&endpoint), "the replica of the bucket is down");
    let (silent, silent_wire) = planned(vec![]);
    registered(&registry, OTHER, TargetClient { disable_proxy: true, arn: OTHER.into(), ..silent });
    let (ctx, head, auth) = caller(app);
    let (opts, targets) = (options(""), bucket_targets(&[ARN, OTHER]));
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: OBJECT, options: &opts, targets: &targets };

    let (found, result, code) = proxy_get_tagging_to_rep_target(&auth, &request, &head, policy::GET_OBJECT_TAGGING_ACTION).await;

    assert_eq!(code, ERR_NONE, "the caller may still learn that this node had no replica to ask");
    assert!(found.is_none());
    let error = result.err.expect("the node says that it had no replica to ask");
    assert!(error.to_string().contains("no available remote replication target"), "{error}");
    assert_eq!(down_wire.take_requests().len(), 0, "a replica known to be down is not asked");
    assert_eq!(silent_wire.take_requests().len(), 0, "a replica with proxying disabled is not asked");
}

#[tokio::test]
async fn a_replica_that_is_down_is_skipped_and_the_one_that_is_up_answers() {
    let (app, registry) = node(ALLOW_TAGGING);
    let (down, down_wire) = planned(vec![]);
    let endpoint = down.endpoint_url();
    registered(&registry, ARN, down);
    app.repl.bucket_target_sys.is_offline(&endpoint);
    tokio::task::yield_now().await;
    app.repl.bucket_target_sys.mark_offline(&endpoint);
    let (up, up_wire) = planned_at("other.example.test", OTHER, vec![Ok(tags_reply())]);
    registered(&registry, OTHER, up);
    let (ctx, head, auth) = caller(app);
    let (opts, targets) = (options(""), bucket_targets(&[ARN, OTHER]));
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: OBJECT, options: &opts, targets: &targets };

    let (found, result, code) = proxy_get_tagging_to_rep_target(&auth, &request, &head, policy::GET_OBJECT_TAGGING_ACTION).await;

    assert_eq!(code, ERR_NONE);
    assert!(result.err.is_none(), "one reachable replica is enough");
    assert_eq!(found.expect("the replica that is up answered").string(), "team=audit");
    assert_eq!(down_wire.take_requests().len(), 0);
    assert_eq!(up_wire.take_requests().len(), 1);
}

/// The caller is authorized for the write of the tags before any replica is touched for it: a caller
/// that may not write the tags of the version has them written nowhere, although a replica was read.

#[tokio::test]
async fn a_caller_that_may_not_write_the_tags_never_has_them_written_at_a_replica() {
    let (app, registry) = node(ALLOW_OBJECT_ONLY);
    let (target, wire) = remote(vec![tags_reply()]);
    registered(&registry, ARN, target);
    let (ctx, head, auth) = caller(app);
    let (opts, targets) = (options(VERSION), bucket_targets(&[ARN]));
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: OBJECT, options: &opts, targets: &targets };

    let (result, code) = proxy_tagging_to_rep_target(&auth, &request, Some(&new_tags()), &head, policy::PUT_OBJECT_TAGGING_ACTION).await;

    assert_eq!(code, ERR_ACCESS_DENIED, "the read of the object does not grant the write of its tags");
    assert!(result.err.is_none(), "the replica that was read is not disclosed to a caller that may not write the tags");
    let requests = wire.take_requests();
    assert_eq!(requests.len(), 1, "the replica is read before the write is refused");
    assert_eq!(requests[0].method(), Method::GET, "no tagging document is ever sent to the replica");
}

/// The tags of a version this node does not have cannot be written when no replica can be asked:
/// the caller learns that, and nothing is attempted at the replica that is down.
#[tokio::test]
async fn a_tagging_write_with_no_replica_to_ask_writes_nothing_and_says_so() {
    let (app, registry) = node(ALLOW_TAGGING);
    let (down, down_wire) = planned(vec![]);
    let endpoint = down.endpoint_url();
    registered(&registry, ARN, down);
    app.repl.bucket_target_sys.is_offline(&endpoint);
    tokio::task::yield_now().await;
    app.repl.bucket_target_sys.mark_offline(&endpoint);
    assert!(app.repl.bucket_target_sys.is_offline(&endpoint), "the only replica of the bucket is down");
    let (ctx, head, auth) = caller(app);
    let (opts, targets) = (options(VERSION), bucket_targets(&[ARN]));
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: OBJECT, options: &opts, targets: &targets };

    let (result, code) = proxy_tagging_to_rep_target(&auth, &request, Some(&new_tags()), &head, policy::PUT_OBJECT_TAGGING_ACTION).await;

    assert_eq!(code, ERR_NONE, "the caller may write the tags of this object");
    let error = result.err.expect("the node says that it had no replica to ask");
    assert!(error.to_string().contains("no available remote replication target"), "{error}");
    assert_eq!(down_wire.take_requests().len(), 0, "a replica known to be down is never asked");
}
