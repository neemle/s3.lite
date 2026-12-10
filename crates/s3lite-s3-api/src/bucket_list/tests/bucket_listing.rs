use super::*;

pub(super) fn bucket(name: &str) -> BucketInfo {
    BucketInfo {
        name: name.into(),
        created: Timestamp::from_unix(1_700_000_000, 0).unwrap(),
        ..Default::default()
    }
}

#[tokio::test]
async fn listing_buckets_requires_credentials_at_the_access_hook() {
    use crate::doubles_tests::signed_peer_request;
    use axum::body::Body;
    use s3lite_services::s3_client::signer::SignRequest;
    use tower::ServiceExt as _;

    let (template, objects) = request(
        "ListBuckets", ("", ""), Method::GET, "/", headers(&[]), ListBucketsInput::default(),
        ScriptedObjects { buckets: vec![bucket("archive")], ..Default::default() },
    );
    let state = Prepared::of(&template.extensions).state;
    let service = crate::stack::build(state, crate::front::service(state));
    let anonymous = http::Request::get("/").header("host", "s3.example").body(Body::empty()).unwrap();

    let error = service.clone().oneshot(anonymous).await.unwrap();

    assert_eq!(error.status(), http::StatusCode::FORBIDDEN);
    assert!(objects.asked().is_empty());
    let body = axum::body::to_bytes(error.into_body(), 4096).await.unwrap();
    assert!(String::from_utf8_lossy(&body).contains("<Code>AccessDenied</Code>"));

    let signed = signed_peer_request(state, SignRequest {
        method: "GET".into(), host: "s3.example".into(), path: "/".into(),
        query: Vec::new(), headers: Vec::new(),
    }, bytes::Bytes::new());
    let response = service.oneshot(signed).await.unwrap();

    assert_eq!(response.status(), http::StatusCode::OK);
    assert_eq!(objects.asked(), ["list_buckets"]);
    let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
    assert!(String::from_utf8_lossy(&body).contains("<Name>archive</Name>"));
}

#[tokio::test]
async fn invalid_bucket_page_size_is_rejected_before_listing_storage() {
    for limit in [0, MAX_BUCKETS + 1] {
        let input = ListBucketsInput {
            max_buckets: Some(limit),
            ..Default::default()
        };
        let (mut req, objects) = request(
            "ListBuckets",
            ("", ""),
            Method::GET,
            "/",
            headers(&[]),
            input,
            ScriptedObjects::default(),
        );
        req.extensions.insert(Caller {
            owner: false,
            cred: Default::default(),
        });

        assert_eq!(
            Adapter.list_buckets(req).await.unwrap_err().code(),
            &S3ErrorCode::InvalidArgument
        );
        assert!(objects.asked().is_empty());
    }
}

#[test]
fn bucket_lists_are_sorted_filtered_and_resume_after_the_last_name() {
    let all = vec![bucket("logs-c"), bucket("archive"), bucket("logs-a"), bucket("logs-b")];
    let (request, _) = request(
        "ListBuckets",
        ("", ""),
        Method::GET,
        "/",
        headers(&[]),
        ListBucketsInput::default(),
        ScriptedObjects::default(),
    );
    let context = Cx::of(&request);
    let first = Paging::of(&ListBucketsInput {
        prefix: Some("logs-".into()),
        max_buckets: Some(2),
        ..Default::default()
    })
    .unwrap();

    let response = output(&context, &first, all.clone());

    assert_eq!(response.prefix.as_deref(), Some("logs-"));
    assert_eq!(response.continuation_token.as_deref(), Some("logs-b"));
    let values = response.buckets.unwrap();
    assert_eq!(
        values
            .iter()
            .map(|bucket| bucket.name.as_deref().unwrap())
            .collect::<Vec<_>>(),
        ["logs-a", "logs-b"]
    );
    assert_eq!(values[0].creation_date, Some(ts(&all[0].created)));
    assert_eq!(values[0].bucket_region.as_deref(), Some("us-east-1"));

    let next = Paging::of(&ListBucketsInput {
        prefix: Some("logs-".into()),
        max_buckets: Some(2),
        continuation_token: response.continuation_token,
        ..Default::default()
    })
    .unwrap();
    let response = output(&context, &next, all);
    assert_eq!(response.continuation_token, None);
    let remaining = response.buckets.unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].name.as_deref(), Some("logs-c"));
}

#[test]
fn bucket_region_filter_accepts_the_local_region_and_omits_other_regions() {
    let (req, _) = request(
        "ListBuckets",
        ("", ""),
        Method::GET,
        "/",
        headers(&[]),
        ListBucketsInput::default(),
        ScriptedObjects::default(),
    );
    Prepared::of(&req.extensions).state.cells.cfg.site.write().region = "eu-west-1".into();
    let context = Cx::of(&req);
    let all = vec![bucket("reports")];

    let page = |region: &str| {
        Paging::of(&ListBucketsInput {
            bucket_region: Some(region.into()),
            ..Default::default()
        })
        .unwrap()
    };
    let local = output(&context, &page("eu-west-1"), all.clone()).buckets.unwrap();
    assert_eq!(local[0].bucket_region.as_deref(), Some("eu-west-1"));
    let other = output(&context, &page("ap-south-1"), all);
    assert!(other.buckets.unwrap().is_empty());
    assert_eq!(other.continuation_token, None);
}
