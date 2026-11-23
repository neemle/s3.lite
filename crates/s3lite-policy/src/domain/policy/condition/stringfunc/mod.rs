//! String condition functions: StringEquals, StringNotEquals, ...IgnoreCase, StringLike, StringNotLike, BinaryEquals
//! (stringfunc.go).
use crate::domain::policy::condition::stringfunc::string_func::string_values;

macro_rules! string_ctor {
    ($(#[$m:meta])* $fname:ident, $ctor:ident) => {
        $(#[$m])*
        pub fn $fname(qualifier: &str, key: Key, values: &[String]) -> std::result::Result<Function, String> {
            $ctor(key, &string_values(values), qualifier)
        }
    };
}

mod string_func;
mod bucket_name;
mod string_func_2;
mod flags;
mod constants;
mod quantum;

pub(crate) use string_func::substitute;
pub use string_func::{
    go_base64_decode, new_binary_equals_func, parse_binary_equals_func, parse_string_equals_func,
    parse_string_equals_ignore_case_func, parse_string_like_func, parse_string_not_equals_func,
    parse_string_not_equals_ignore_case_func, parse_string_not_like_func,
};
pub use bucket_name::check_valid_bucket_name;
pub use string_func_2::StringFunc;

use string_func::{like_decision};
use flags::{Flags};
use constants::{BINARY, EQ, EQ_IGNORE_CASE, NE, NE_IGNORE_CASE};
use quantum::{Quantum};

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

string_ctor!(
    /// NewStringEqualsFunc - returns new StringEquals function.
    new_string_equals_func,
    parse_string_equals_func
);

string_ctor!(
    /// NewStringNotEqualsFunc - returns new StringNotEquals function.
    new_string_not_equals_func,
    parse_string_not_equals_func
);

string_ctor!(
    /// NewStringEqualsIgnoreCaseFunc - returns new StringEqualsIgnoreCase function.
    new_string_equals_ignore_case_func,
    parse_string_equals_ignore_case_func
);

string_ctor!(
    /// NewStringNotEqualsIgnoreCaseFunc - returns new StringNotEqualsIgnoreCase function.
    new_string_not_equals_ignore_case_func,
    parse_string_not_equals_ignore_case_func
);

string_ctor!(
    /// NewStringLikeFunc - returns new StringLike function.
    new_string_like_func,
    parse_string_like_func
);

string_ctor!(
    /// NewStringNotLikeFunc - returns new StringNotLike function.
    new_string_not_like_func,
    parse_string_not_like_func
);
