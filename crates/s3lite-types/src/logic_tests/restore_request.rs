use crate::reloc::iam::{
    GroupInfo, IamRevision, IamRevisionIndex, MappedPolicyMap, PolicyDoc, REG_USER,
    STATUS_ENABLED, STS_USER, SVC_USER, UNKNOWN_IAM_USER_TYPE, default_policy_doc,
    get_group_info_path, get_mapped_policy_path, get_policy_doc_path, get_user_identity_path,
    iam_mapping_parent_path, mapped_policies_to_map, new_group_info, new_mapped_policy,
    new_policy_doc, new_user_identity,
};
use s3lite_time::Timestamp;
use crate::reloc::ilm::{
    LcEventSrc, completed_restore_obj, is_restored_object_on_disk, ongoing_restore_obj,
    parse_restore_obj_status, parse_restore_request,
};

#[test]
fn a_restore_request_is_read_from_xml() {
    let request = parse_restore_request(&b"<RestoreRequest><Days>3</Days><Tier>Standard</Tier></RestoreRequest>"[..]).unwrap();
    assert_eq!((request.days, request.tier.as_str()), (3, "Standard"));
    assert!(parse_restore_request(&b"not xml"[..]).is_err());
}
