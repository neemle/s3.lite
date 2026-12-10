use super::*;

fn translated(error: object_store::Error, object: &str) -> anyhow::Error {
    faulty("").0.to_object_error(error, object)
}

pub(super) fn source() -> Box<dyn std::error::Error + Send + Sync> {
    "provider".into()
}

#[test]
fn provider_errors_are_object_layer_errors() {
    let not_found = || object_store::Error::NotFound { path: "p".to_string(), source: source() };
    let missing_object = translated(not_found(), "o");
    assert!(s3lite_errkit::find::<_, ObjectNotFound>(&missing_object).is_some(), "{missing_object:#}");
    let missing_bucket = translated(not_found(), "");
    assert!(s3lite_errkit::find::<_, BucketNotFound>(&missing_bucket).is_some(), "{missing_bucket:#}");
    for marker in ["ContainerNotFound", "ContainerBeingDeleted", "NoSuchBucket", "bucket does not exist"] {
        let error = translated(object_store::Error::Generic { store: "cloud", source: marker.into() }, "o");
        assert!(s3lite_errkit::find::<_, BucketNotFound>(&error).is_some(), "{marker}: {error:#}");
    }
    let denied = translated(object_store::Error::PermissionDenied { path: "p".to_string(), source: source() }, "o");
    assert!(s3lite_errkit::find::<_, PrefixAccessDenied>(&denied).is_some(), "{denied:#}");
    let unauthenticated = translated(object_store::Error::Unauthenticated { path: "p".to_string(), source: source() }, "o");
    assert!(s3lite_errkit::find::<_, PrefixAccessDenied>(&unauthenticated).is_some(), "{unauthenticated:#}");
    let other = translated(object_store::Error::NotSupported { source: source() }, "o");
    assert!(s3lite_errkit::find::<_, object_store::Error>(&other).is_some(), "an error of no kind of ours stays as it is");
}

#[test]
fn the_cloud_clients_retry_a_few_times() {
    assert_eq!(tier_retry_config().max_retries, 3);
    assert_eq!(tier_retry_config().retry_timeout, Duration::from_secs(30));
}

#[test]
fn the_destination_is_below_the_prefix_when_there_is_one() {
    assert_eq!(faulty("p").0.get_dest("x/y"), "p/x/y");
    assert_eq!(faulty("").0.get_dest("x/y"), "x/y");
}

#[tokio::test]
async fn a_source_that_breaks_before_its_first_chunk_is_read_stores_nothing() {
    let (tier, store) = faulty("");
    let error = tier.put("object", Box::new(Failing { first: Vec::new() }), 10, HashMap::new()).await.unwrap_err();
    assert!(error.to_string().contains("the source broke"), "{error:#}");
    assert!(store.inner.get(&StorePath::from("object")).await.is_err());
}

#[tokio::test]
async fn parts_that_the_store_refuses_stop_the_upload_while_it_goes_on() {
    let (tier, store) = faulty("");
    failing(&store, Fails::Part);
    // more chunks than uploads at a time: the refusal of the first ones is found before the last chunk is read
    let size = CHUNK * (crate::cmd::UPLOAD_CONCURRENCY + 2);
    let error = tier.put("object", reader(&data(size)), size as i64, HashMap::new()).await.unwrap_err();
    assert!(error.to_string().contains("the store refuses"), "{error:#}");
}
