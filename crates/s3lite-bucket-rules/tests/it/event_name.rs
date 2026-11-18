//! Event names: the S3 string forms, abbreviation expansion, bit masks and the JSON / XML encodings.
use s3lite_bucket_rules::internal::event::*;

const SINGLES: &[(Name, &str)] = &[
    (OBJECT_ACCESSED_GET, "s3:ObjectAccessed:Get"),
    (OBJECT_ACCESSED_HEAD, "s3:ObjectAccessed:Head"),
    (OBJECT_CREATED_PUT, "s3:ObjectCreated:Put"),
    (OBJECT_CREATED_POST, "s3:ObjectCreated:Post"),
    (OBJECT_CREATED_COPY, "s3:ObjectCreated:Copy"),
    (OBJECT_CREATED_COMPLETE_MULTIPART_UPLOAD, "s3:ObjectCreated:CompleteMultipartUpload"),
    (OBJECT_REMOVED_DELETE, "s3:ObjectRemoved:Delete"),
    (OBJECT_REMOVED_DELETE_MARKER_CREATED, "s3:ObjectRemoved:DeleteMarkerCreated"),
    (BUCKET_CREATED, "s3:BucketCreated:*"),
    (BUCKET_REMOVED, "s3:BucketRemoved:*"),
    (OBJECT_REPLICATION_FAILED, "s3:Replication:OperationFailedReplication"),
    (OBJECT_RESTORE_COMPLETED, "s3:ObjectRestore:Completed"),
    (OBJECT_TRANSITION_COMPLETE, "s3:ObjectTransition:Complete"),
    (ILM_DEL_MARKER_EXPIRATION_DELETE, "s3:LifecycleDelMarkerExpiration:Delete"),
];

const ABBREVIATIONS: &[(Name, &str)] = &[
    (OBJECT_ACCESSED_ALL, "s3:ObjectAccessed:*"),
    (OBJECT_CREATED_ALL, "s3:ObjectCreated:*"),
    (OBJECT_REMOVED_ALL, "s3:ObjectRemoved:*"),
    (OBJECT_REPLICATION_ALL, "s3:Replication:*"),
    (OBJECT_RESTORE_ALL, "s3:ObjectRestore:*"),
    (OBJECT_TRANSITION_ALL, "s3:ObjectTransition:*"),
];

#[test]
fn every_name_prints_and_parses_back() {
    for (name, text) in SINGLES.iter().chain(ABBREVIATIONS) {
        assert_eq!(name.string(), *text);
        assert_eq!(name.to_string(), *text);
        assert_eq!(parse_name(text).unwrap(), *name, "{text}");
    }
}

#[test]
fn unknown_names_are_refused_with_the_name_in_the_error() {
    for bad in ["", "s3:ObjectCreated:put", "ObjectCreated:Put", "s3:*", "s3:ObjectCreated:"] {
        let error = parse_name(bad).expect_err(bad);
        assert!(is_event_error(&error), "{bad}: a typed event error");
        assert!(error.to_string().contains(bad), "{bad}: {error}");
    }
}

#[test]
fn abbreviations_expand_to_their_members() {
    let created = OBJECT_CREATED_ALL.expand();
    assert_eq!(created.len(), 8);
    assert!(created.contains(&OBJECT_CREATED_PUT) && created.contains(&OBJECT_CREATED_DELETE_TAGGING));
    assert_eq!(OBJECT_REMOVED_ALL.expand().len(), 4);
    assert_eq!(OBJECT_ACCESSED_ALL.expand().len(), 5);
    assert_eq!(OBJECT_SCANNER_ALL.expand(), vec![OBJECT_MANY_VERSIONS, OBJECT_LARGE_VERSIONS, PREFIX_MANY_FOLDERS]);
    assert_eq!(OBJECT_CREATED_PUT.expand(), vec![OBJECT_CREATED_PUT], "a single name expands to itself");
    assert_eq!(EVERYTHING.expand().len(), (OBJECT_SINGLE_TYPES_END.0 - 1) as usize);
}

#[test]
fn masks_are_one_bit_per_single_name_and_the_union_for_abbreviations() {
    assert_eq!(OBJECT_ACCESSED_GET.mask(), 1);
    assert_eq!(OBJECT_CREATED_PUT.mask(), 1 << 8);
    assert_eq!(OBJECT_CREATED_PUT.mask().count_ones(), 1);
    let mut union = 0u64;
    for n in OBJECT_CREATED_ALL.expand() {
        union |= n.mask();
    }
    assert_eq!(OBJECT_CREATED_ALL.mask(), union);
    assert_eq!(EVERYTHING.mask(), (1u64 << (OBJECT_SINGLE_TYPES_END.0 - 1)) - 1, "all single names, nothing else");
    assert_eq!(OBJECT_CREATED_ALL.mask() & OBJECT_REMOVED_ALL.mask(), 0);
}

#[test]
fn json_and_xml_use_the_string_form() {
    let json = OBJECT_CREATED_PUT.marshal_json().unwrap();
    assert_eq!(json, br#""s3:ObjectCreated:Put""#);
    let mut n = Name::default();
    n.unmarshal_json(&json).unwrap();
    assert_eq!(n, OBJECT_CREATED_PUT);
    assert_eq!(OBJECT_REMOVED_ALL.marshal_xml("Event").unwrap(), "<Event>s3:ObjectRemoved:*</Event>");
    n.unmarshal_xml("s3:ObjectAccessed:Head").unwrap();
    assert_eq!(n, OBJECT_ACCESSED_HEAD);
    assert_eq!(serde_json::to_string(&BUCKET_CREATED).unwrap(), r#""s3:BucketCreated:*""#);
}

#[test]
fn bad_json_and_xml_leave_the_value_untouched() {
    let mut n = OBJECT_CREATED_PUT;
    assert!(n.unmarshal_json(b"42").is_err());
    assert!(n.unmarshal_json(b"not json").is_err());
    assert!(n.unmarshal_json(br#""s3:Nope""#).is_err());
    assert!(n.unmarshal_xml("s3:Nope").is_err());
    assert_eq!(n, OBJECT_CREATED_PUT);
    assert!(serde_json::from_str::<Name>(r#""s3:Nope""#).is_err());
}
