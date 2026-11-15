//! Event names: the S3 string forms, abbreviation expansion, bit masks and the JSON / XML encodings.
use s3lite_bucket_rules::internal::event::*;

const SINGLES: &[(Name, &str)] = &[
    (ObjectAccessedGet, "s3:ObjectAccessed:Get"),
    (ObjectAccessedHead, "s3:ObjectAccessed:Head"),
    (ObjectCreatedPut, "s3:ObjectCreated:Put"),
    (ObjectCreatedPost, "s3:ObjectCreated:Post"),
    (ObjectCreatedCopy, "s3:ObjectCreated:Copy"),
    (ObjectCreatedCompleteMultipartUpload, "s3:ObjectCreated:CompleteMultipartUpload"),
    (ObjectRemovedDelete, "s3:ObjectRemoved:Delete"),
    (ObjectRemovedDeleteMarkerCreated, "s3:ObjectRemoved:DeleteMarkerCreated"),
    (BucketCreated, "s3:BucketCreated:*"),
    (BucketRemoved, "s3:BucketRemoved:*"),
    (ObjectReplicationFailed, "s3:Replication:OperationFailedReplication"),
    (ObjectRestoreCompleted, "s3:ObjectRestore:Completed"),
    (ObjectTransitionComplete, "s3:ObjectTransition:Complete"),
    (ILMDelMarkerExpirationDelete, "s3:LifecycleDelMarkerExpiration:Delete"),
];

const ABBREVIATIONS: &[(Name, &str)] = &[
    (ObjectAccessedAll, "s3:ObjectAccessed:*"),
    (ObjectCreatedAll, "s3:ObjectCreated:*"),
    (ObjectRemovedAll, "s3:ObjectRemoved:*"),
    (ObjectReplicationAll, "s3:Replication:*"),
    (ObjectRestoreAll, "s3:ObjectRestore:*"),
    (ObjectTransitionAll, "s3:ObjectTransition:*"),
];

#[test]
fn every_name_prints_and_parses_back() {
    for (name, text) in SINGLES.iter().chain(ABBREVIATIONS) {
        assert_eq!(name.String(), *text);
        assert_eq!(name.to_string(), *text);
        assert_eq!(ParseName(text).unwrap(), *name, "{text}");
    }
}

#[test]
fn unknown_names_are_refused_with_the_name_in_the_error() {
    for bad in ["", "s3:ObjectCreated:put", "ObjectCreated:Put", "s3:*", "s3:ObjectCreated:"] {
        let err = ParseName(bad).expect_err(bad);
        assert!(IsEventError(&err), "{bad}: a typed event error");
        assert!(err.to_string().contains(bad), "{bad}: {err}");
    }
}

#[test]
fn abbreviations_expand_to_their_members() {
    let created = ObjectCreatedAll.Expand();
    assert_eq!(created.len(), 8);
    assert!(created.contains(&ObjectCreatedPut) && created.contains(&ObjectCreatedDeleteTagging));
    assert_eq!(ObjectRemovedAll.Expand().len(), 4);
    assert_eq!(ObjectAccessedAll.Expand().len(), 5);
    assert_eq!(ObjectScannerAll.Expand(), vec![ObjectManyVersions, ObjectLargeVersions, PrefixManyFolders]);
    assert_eq!(ObjectCreatedPut.Expand(), vec![ObjectCreatedPut], "a single name expands to itself");
    assert_eq!(Everything.Expand().len(), (objectSingleTypesEnd.0 - 1) as usize);
}

#[test]
fn masks_are_one_bit_per_single_name_and_the_union_for_abbreviations() {
    assert_eq!(ObjectAccessedGet.Mask(), 1);
    assert_eq!(ObjectCreatedPut.Mask(), 1 << 8);
    assert_eq!(ObjectCreatedPut.Mask().count_ones(), 1);
    let mut union = 0u64;
    for n in ObjectCreatedAll.Expand() {
        union |= n.Mask();
    }
    assert_eq!(ObjectCreatedAll.Mask(), union);
    assert_eq!(Everything.Mask(), (1u64 << (objectSingleTypesEnd.0 - 1)) - 1, "all single names, nothing else");
    assert_eq!(ObjectCreatedAll.Mask() & ObjectRemovedAll.Mask(), 0);
}

#[test]
fn json_and_xml_use_the_string_form() {
    let json = ObjectCreatedPut.MarshalJSON().unwrap();
    assert_eq!(json, br#""s3:ObjectCreated:Put""#);
    let mut n = Name::default();
    n.UnmarshalJSON(&json).unwrap();
    assert_eq!(n, ObjectCreatedPut);
    assert_eq!(ObjectRemovedAll.MarshalXML("Event").unwrap(), "<Event>s3:ObjectRemoved:*</Event>");
    n.UnmarshalXML("s3:ObjectAccessed:Head").unwrap();
    assert_eq!(n, ObjectAccessedHead);
    assert_eq!(serde_json::to_string(&BucketCreated).unwrap(), r#""s3:BucketCreated:*""#);
}

#[test]
fn bad_json_and_xml_leave_the_value_untouched() {
    let mut n = ObjectCreatedPut;
    assert!(n.UnmarshalJSON(b"42").is_err());
    assert!(n.UnmarshalJSON(b"not json").is_err());
    assert!(n.UnmarshalJSON(br#""s3:Nope""#).is_err());
    assert!(n.UnmarshalXML("s3:Nope").is_err());
    assert_eq!(n, ObjectCreatedPut);
    assert!(serde_json::from_str::<Name>(r#""s3:Nope""#).is_err());
}
