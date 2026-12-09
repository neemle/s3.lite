use super::*;

fn authenticated_listing(
    input: ListBucketsInput,
    objects: ScriptedObjects,
    owner: bool,
) -> (S3Request<ListBucketsInput>, Arc<ScriptedObjects>) {
    let (mut request, objects) = request("ListBuckets", ("", ""), Method::GET, "/", headers(&[]), input, objects);
    let prepared = Prepared::of(&request.extensions);
    let credentials = Credentials {
        access_key: if owner { "owner" } else { "bucket-reader" }.to_string(),
        secret_key: "test-credential".into(),
        status: auth::ACCOUNT_ON.into(),
        ..Default::default()
    };
    let context = Cx::of(&request);
    let info = context.info();
    info.set_cred(credentials.clone());
    info.set_owner(owner);
    let iam = new_iam_handle(AuthCtx::of(prepared.state));
    prepared.state.iam.iam_sys.svc_set(Some(iam));
    request.extensions.insert(Caller {
        cred: credentials,
        owner,
    });
    (request, objects)
}

#[tokio::test]
async fn a_restricted_listing_hides_all_buckets_when_iam_is_unavailable() {
    let (request, _) = authenticated_listing(
        ListBucketsInput::default(), ScriptedObjects::default(), false,
    );
    let context = Cx::of(&request);
    let caller = request.extensions.get::<Caller>().unwrap();
    context.state.iam.iam_sys.svc_set(None);

    let buckets = visible(&context, caller, vec![bucket("private-data")]).await;

    assert!(buckets.is_empty());
}

#[tokio::test]
async fn the_owner_can_list_all_buckets_with_a_prefix_and_a_limit() {
    let (request, objects) = authenticated_listing(
        ListBucketsInput {
            prefix: Some("logs-".into()),
            max_buckets: Some(1),
            ..Default::default()
        },
        ScriptedObjects {
            buckets: vec![bucket("logs-b"), bucket("archive"), bucket("logs-a")],
            ..Default::default()
        },
        true,
    );

    let output = Adapter.list_buckets(request).await.unwrap().output;

    let listed = output.buckets.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name.as_deref(), Some("logs-a"));
    assert_eq!(output.continuation_token.as_deref(), Some("logs-a"));
    assert_eq!(objects.asked(), ["list_buckets"]);
}

#[tokio::test]
async fn a_bucket_reader_sees_the_buckets_their_policy_allows_to_list_or_locate() {
    let (request, objects) = authenticated_listing(
        ListBucketsInput::default(),
        ScriptedObjects {
            buckets: vec![bucket("locations"), bucket("private"), bucket("logs")],
            ..Default::default()
        },
        false,
    );
    let caller = request.extensions.get::<Caller>().unwrap();
    let state = Prepared::of(&request.extensions).state;
    let iam = iam_system(&state.iam);
    iam.init_store(objects.clone(), None);
    let policy = policy::parse_config(
        br#"{
        "Version": "2012-10-17",
        "Statement": [
            {"Effect":"Allow","Action":"s3:ListBucket","Resource":"arn:aws:s3:::logs"},
            {"Effect":"Allow","Action":"s3:GetBucketLocation","Resource":"arn:aws:s3:::locations"}
        ]
    }"#
        .as_slice(),
    )
    .unwrap();
    {
        let store = iam.store();
        let mut cache = store.lock().await;
        let name = caller.cred.access_key.clone();
        cache
            .iam_users_map
            .insert(name.clone(), new_user_identity(caller.cred.clone()));
        cache
            .iam_policy_docs_map
            .insert("bucket-visibility".into(), new_policy_doc(policy));
        cache
            .iam_user_policy_map
            .insert(name, new_mapped_policy("bucket-visibility"));
    }

    let output = Adapter.list_buckets(request).await.unwrap().output;

    let listed = output.buckets.unwrap();
    assert_eq!(
        listed
            .iter()
            .map(|entry| entry.name.as_deref().unwrap())
            .collect::<Vec<_>>(),
        ["locations", "logs"]
    );
    assert_eq!(objects.asked(), ["list_buckets"]);
}

#[tokio::test]
async fn a_caller_without_bucket_permissions_cannot_list_buckets() {
    let (request, objects) = authenticated_listing(
        ListBucketsInput::default(),
        ScriptedObjects {
            buckets: vec![bucket("private")],
            ..Default::default()
        },
        false,
    );

    let error = Adapter.list_buckets(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::AccessDenied);
    assert_eq!(objects.asked(), ["list_buckets"]);
}

#[tokio::test]
async fn a_failed_storage_listing_returns_an_error_instead_of_an_empty_page() {
    let (request, objects) = authenticated_listing(
        ListBucketsInput::default(),
        ScriptedObjects {
            listing_fail: Some("bucket storage unavailable".into()),
            ..Default::default()
        },
        true,
    );

    let error = Adapter.list_buckets(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::InternalError);
    assert_eq!(objects.asked(), ["list_buckets"]);
}
