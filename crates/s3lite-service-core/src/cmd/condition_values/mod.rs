#![warn(unused_must_use)]

mod condition_values;
mod condition_values_builder;
mod constants;
mod condition_value_source;

pub use condition_values::{
    accepts_condition_value_source, authentication_kind, declared_payload_sha256,
    get_condition_values, get_condition_values_with_existing_tags, get_condition_values_with_tags,
    is_internal_condition_key, merge_client_supplied, principal_type, signature_version,
};
pub use condition_values_builder::ConditionValues;
pub use constants::{
    CLIENT_SUPPLIED_CONDITION_KEYS, CONDITION_VALUE_FROM_HEADER, CONDITION_VALUE_FROM_QUERY,
    INTERNAL_CONDITION_KEYS, INTERNAL_CONDITION_KEY_PREFIXES,
};
pub use condition_value_source::ConditionValueSource;
