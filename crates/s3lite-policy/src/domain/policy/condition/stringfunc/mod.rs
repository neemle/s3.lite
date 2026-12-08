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
mod string_func_eval;
mod flags;
mod constants;
mod quantum;

pub use string_func::{
    wire_base64_decode, new_binary_equals_func, parse_binary_equals_func, parse_string_equals_func,
    parse_string_equals_ignore_case_func, parse_string_like_func, parse_string_not_equals_func,
    parse_string_not_equals_ignore_case_func, parse_string_not_like_func,
};
pub use bucket_name::check_valid_bucket_name;
pub use string_func_eval::StringFunc;


use crate::domain::policy::condition::func::Function;
use crate::domain::policy::condition::key::Key;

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
