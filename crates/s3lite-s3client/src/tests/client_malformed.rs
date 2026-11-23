//! Malformed or unusual server answers: every parser reports garbage as an error, optional parts may be missing.
use crate::tests::common::{client, constant};
use super::fake::{Resp};
use crate::{ListObjectsOptions};

#[tokio::test]
async fn versioning_without_excluded_prefixes() {
    let fake = constant(Resp::xml(200, "<VersioningConfiguration><Status>Suspended</Status></VersioningConfiguration>")).await;
    let bucket_versioning = client(&fake).get_bucket_versioning(&(), "bucket").await.unwrap();
    assert!(bucket_versioning.status == "Suspended" && !bucket_versioning.enabled());
    assert!(bucket_versioning.excluded_prefixes.is_empty());
}

#[tokio::test]
async fn listing_errors_can_be_cloned_with_the_item() {
    let fake = constant(Resp::error(403, "AccessDenied", "denied")).await;
    let mut receiver = client(&fake).list_objects(&(), "bucket", ListObjectsOptions::default());
    let item = receiver.recv().await.unwrap();
    let copy = item.clone();
    assert_eq!(copy.err.as_ref().unwrap().to_string(), item.err.as_ref().unwrap().to_string());
}

