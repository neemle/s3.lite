mod authorize_versioned;
mod object_tags;
mod explicit_deny_check;
mod constants;
mod tag_demands;
mod unread_tag_mappings;

pub use authorize_versioned::{
    authorize_versioned_request_with_existing_tags,
    authorize_versioned_request_with_potential_tags,
    authorize_versioned_request_with_tag_candidates, authorize_versioned_request_with_tags_with,
    authorize_versioned_request_with_unread_tags, can_potentially_allow_action_with,
    is_action_explicitly_denied_with, object_version_action, session_policy_of,
    with_scoped_req_object,
};
pub use object_tags::{
    authorize_request_with_tag_candidates, authorize_request_with_unread_tags,
    can_return_object_tags_header, combine_existing_object_tags,
    existing_object_tags_candidates_for, policy_existing_object_tags_with,
    unique_existing_object_tag_maps,
};
pub use constants::MAX_EXISTING_TAG_CANDIDATES;
pub use unread_tag_mappings::UnreadTagMappings;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod explicit_deny_tests;
#[cfg(test)]
mod bucket_policy_tests;
#[cfg(test)]
mod root_grant_tests;

