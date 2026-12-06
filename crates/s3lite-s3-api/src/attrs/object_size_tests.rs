use super::*;
use crate::doubles_tests::{ScriptMetadata, ScriptNotifier, ScriptPolicy, ScriptedObjects, request_with_notifier};
use crate::s3::Adapter;
use http::{HeaderMap, Method};
use s3lite_types::reloc::misc::COMPRESSION_ALGORITHM_V2;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use s3s::S3;

#[tokio::test]
async fn attributes_report_an_error_when_the_requested_object_size_is_unreadable() {
    let (request, objects, _, notifier) = request_with_notifier(
        "GetObjectAttributes", ("records", "archive"), Method::GET, "/records/archive?attributes", HeaderMap::new(),
        GetObjectAttributesInput {
            bucket: "records".into(), key: "archive".into(),
            object_attributes: vec![ObjectAttributes::from_static("ObjectSize")],
            ..Default::default()
        },
        ScriptedObjects {
            object: Some(ObjectInfo {
                bucket: "records".into(), name: "archive".into(), size: 128,
                user_defined: HashMap::from([(
                    format!("{RESERVED_METADATA_PREFIX}compression"), COMPRESSION_ALGORITHM_V2.into(),
                )]),
                ..Default::default()
            }),
            ..Default::default()
        },
        ScriptPolicy::default(), ScriptMetadata::default(), ScriptNotifier::default(),
    );

    let error = Adapter.get_object_attributes(request).await.unwrap_err();

    assert_eq!(error.code().as_str(), "XS3liteInvalidDecompressedSize");
    assert_eq!(objects.asked(), ["get_object_info records archive"]);
    assert!(notifier.calls.lock().is_empty());
}
