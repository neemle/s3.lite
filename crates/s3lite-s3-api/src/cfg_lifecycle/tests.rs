use super::*;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, headers, request_with_metadata};
use s3lite_services::internal::bucket::object::lock::Retention;
use s3lite_types::cmd::BucketInfo;

#[tokio::test]
async fn get_preserves_the_configured_delete_marker_and_all_versions_expiration() {
    let xml = b"<LifecycleConfiguration>\
        <Rule><ID>old-markers</ID><Status>Enabled</Status><Filter><Prefix>archive/</Prefix></Filter>\
        <DelMarkerExpiration><Days>7</Days></DelMarkerExpiration></Rule>\
        <Rule><ID>old-versions</ID><Status>Enabled</Status><Filter><Prefix>logs/</Prefix></Filter>\
        <Expiration><Days>30</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration></Rule>\
        <ExpiryUpdatedAt>2026-11-30T08:00:00Z</ExpiryUpdatedAt></LifecycleConfiguration>";
    let stored = Lifecycle::unmarshal_xml_bytes(xml).unwrap();
    stored.ensure_valid(&Retention::default()).unwrap();
    let input = GetBucketLifecycleConfigurationInput { bucket: "bucket".into(), ..Default::default() };
    let layer = ScriptedObjects { bucket: Some(BucketInfo::default()), ..Default::default() };
    let metadata = ScriptMetadata { lifecycle: Some(stored), ..Default::default() };
    let (request, _, _) = request_with_metadata(
        "GetBucketLifecycleConfiguration", ("bucket", ""), http::Method::GET, "/bucket?lifecycle",
        headers(&[]), input, layer, ScriptPolicy::default(), metadata,
    );

    let rules = get_bucket_lifecycle_configuration(request).await.unwrap().output.rules.unwrap();

    assert_eq!(rules.len(), 2);
    assert_eq!(rules[0].id.as_deref(), Some("old-markers"));
    assert_eq!(rules[0].del_marker_expiration.as_ref().and_then(|expiry| expiry.days), Some(7));
    assert_eq!(rules[1].id.as_deref(), Some("old-versions"));
    let expiration = rules[1].expiration.as_ref().unwrap();
    assert_eq!(expiration.days, Some(30));
    assert_eq!(expiration.expired_object_all_versions, Some(true));
}
