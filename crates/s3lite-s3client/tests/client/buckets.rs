//! The calls about buckets: existence, the list and the configurations.
use crate::endpoint::{client, constant, document};
use s3lite_testkit::scripted_http::Resp;

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_exists_or_does_not_and_other_failures_are_errors() {
    let fake = constant(Resp::ok()).await;
    assert!(client(&fake).bucket_exists(&(), "photos").await.unwrap());
    assert_eq!(
        (fake.last().method.as_str(), fake.last().path.as_str()),
        ("HEAD", "/photos/")
    );
    let missing = constant(Resp::error(404, "NoSuchBucket", "none")).await;
    assert!(!client(&missing).bucket_exists(&(), "photos").await.unwrap());
    let refused = constant(Resp::error(403, "AccessDenied", "no")).await;
    assert!(client(&refused).bucket_exists(&(), "photos").await.is_err());
    assert!(client(&fake).bucket_exists(&(), "Not A Bucket").await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_buckets_are_listed_with_their_dates() {
    let entry = "<Bucket><Name>photos</Name><CreationDate>2024-01-02T03:04:05.000Z</CreationDate></Bucket>";
    let undated = "<Bucket><Name>notes</Name></Bucket>";
    let fake = constant(document(
        "ListAllMyBucketsResult",
        &format!("<Buckets>{entry}{undated}</Buckets>"),
    ))
    .await;
    let buckets = client(&fake).list_buckets(&()).await.unwrap();
    let names: Vec<&str> = buckets.iter().map(|bucket| bucket.name.as_str()).collect();
    assert_eq!(names, ["photos", "notes"]);
    let none = constant(document("ListAllMyBucketsResult", "")).await;
    assert!(client(&none).list_buckets(&()).await.unwrap().is_empty());
    let broken = constant(Resp::ok().body(b"not xml")).await;
    assert!(client(&broken).list_buckets(&()).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_versioning_of_a_bucket_is_read() {
    let content = "<Status>Enabled</Status><MfaDelete>Disabled</MfaDelete><ExcludeFolders>true</ExcludeFolders>\
                   <ExcludedPrefixes><Prefix>tmp/</Prefix></ExcludedPrefixes>";
    let fake = constant(document("VersioningConfiguration", content)).await;
    let config = client(&fake).get_bucket_versioning(&(), "photos").await.unwrap();
    assert!(config.enabled() && config.exclude_folders);
    assert_eq!(config.excluded_prefixes, ["tmp/"]);
    assert!(fake.last().has_query("versioning"));
    let unset = constant(Resp::ok()).await;
    assert!(
        !client(&unset)
            .get_bucket_versioning(&(), "photos")
            .await
            .unwrap()
            .enabled()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_object_lock_of_a_bucket_has_its_default_retention() {
    for (period, unit) in [("<Days>3</Days>", "DAYS"), ("<Years>3</Years>", "YEARS")] {
        let rule = format!("<Rule><DefaultRetention><Mode>GOVERNANCE</Mode>{period}</DefaultRetention></Rule>");
        let content = format!("<ObjectLockEnabled>Enabled</ObjectLockEnabled>{rule}");
        let fake = constant(document("ObjectLockConfiguration", &content)).await;
        let (lock, mode, validity, found) = client(&fake).get_object_lock_config(&(), "photos").await.unwrap();
        assert_eq!(
            (lock.as_str(), validity, found.as_deref()),
            ("Enabled", Some(3), Some(unit))
        );
        assert_eq!(mode.map(|mode| mode.0), Some("GOVERNANCE".to_string()));
    }
    let bare = constant(document(
        "ObjectLockConfiguration",
        "<ObjectLockEnabled>Enabled</ObjectLockEnabled>",
    ))
    .await;
    let (_, mode, validity, unit) = client(&bare).get_object_lock_config(&(), "photos").await.unwrap();
    assert!(mode.is_none() && validity.is_none() && unit.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_client_names_its_endpoint_and_application() {
    let fake = constant(Resp::ok()).await;
    let client = client(&fake);
    client.set_app_info("", "1");
    client.set_app_info("integration", "1.2");
    client.bucket_exists(&(), "photos").await.unwrap();
    let agent = fake.last().header("user-agent").unwrap_or_default().to_string();
    assert!(agent.contains("integration/1.2"), "{agent}");
    assert!(client.endpoint_url().string().contains(&fake.host()));
    assert!(format!("{client:?}").contains("endpoint"));
}
