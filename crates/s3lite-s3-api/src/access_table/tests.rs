use super::*;

#[test]
fn head_bucket_is_allowed_by_either_action() {
    assert_eq!(actions_of("HeadBucket"), vec![policy::HEAD_BUCKET_ACTION, policy::LIST_BUCKET_ACTION]);
    assert_eq!(actions_of("GetBucketLocation"), vec![policy::GET_BUCKET_LOCATION_ACTION]);
}

#[test]
fn an_operation_that_authorizes_inside_has_no_plain_action() {
    for op in ["GetObject", "HeadObject", "CopyObject", "DeleteObject", "DeleteObjects", "PutObjectTagging", "PutBucketTagging", "ListBuckets", "NoSuchOperation"] {
        assert!(actions_of(op).is_empty(), "{op}");
    }
}

#[test]
fn the_api_names_are_the_ones_of_the_old_handlers() {
    assert_eq!(api_name("CreateBucket"), "PutBucket");
    assert_eq!(api_name("UploadPart"), "PutObjectPart");
    assert_eq!(api_name("GetObject"), "GetObject");
}

#[test]
fn every_name_in_the_tables_is_listed_once_per_action() {
    for (i, (op, action)) in PLAIN_ACTIONS.iter().enumerate() {
        assert!(!PLAIN_ACTIONS[i + 1..].iter().any(|(other_operation, other_action)| other_operation == op && other_action == action), "{op} twice with one action");
    }
}
