use base64::Engine as _;
use crate::domain::policy::condition::func::Function;
use crate::domain::policy::condition::key::Key;
use crate::domain::policy::condition::keyname::KeyName;
use crate::domain::policy::condition::keynames_gen::{
    COMMON_KEYS, S3_X_AMZ_CONTENT_SHA256, S3_X_AMZ_COPY_SOURCE, S3_X_AMZ_METADATA_DIRECTIVE,
    S3_X_AMZ_SERVER_SIDE_ENCRYPTION, S3_X_AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM,
};
use crate::domain::policy::condition::name::{
    BINARY_EQUALS, FOR_ALL_VALUES, Name, QUALIFIERS, STRING_EQUALS, STRING_EQUALS_IGNORE_CASE,
    STRING_LIKE, STRING_NOT_EQUALS, STRING_NOT_EQUALS_IGNORE_CASE, STRING_NOT_LIKE,
};
use crate::domain::policy::condition::value::{
    Value, ValueSet, get_values_by_key, new_string_value, new_value_set, path2_bucket_and_object,
};
use crate::domain::policy::gojson::{go_quote, go_string_from_bytes};
use crate::domain::policy::types::go_to_lower;
use s3lite_kernel::domain::kernel::wildcard;
use std::collections::HashMap;
use crate::domain::kernel::set::StringSet;

/// Quantum - up to four base64 symbols read from the input: their values, how many there were and where the
/// input went on (and whether garbage follows the padding).
pub(super) struct Quantum {
    pub(super) dbuf: [u32; 4],
    pub(super) dlen: usize,
    pub(super) si: usize,
    pub(super) trailing: Option<usize>,
}
