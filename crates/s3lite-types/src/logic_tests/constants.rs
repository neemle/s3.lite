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

pub(super) const USER_PATH: &str = "config/iam/users/alice/identity.json";
