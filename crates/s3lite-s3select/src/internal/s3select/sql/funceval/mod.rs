//! PORT OF go-src/internal/s3select/sql/funceval.go (568 lines)

#![warn(unused_must_use)]

mod err_handle;
mod string_cast;
mod func_expr_impls;
mod constants;
mod expression_impls;

pub(crate) use err_handle::{
    charlen, coalesce, err_cast_failure, err_non_string_trim_arg, err_non_timestamp_arg,
    err_unimplemented_cast, err_unsupported_cast, float_cast, handle_date_add, handle_date_diff,
    handle_sql_extract, handle_sql_substring, handle_sql_trim, handle_utc_now, int_cast,
    lower_case, nullif, upper_case,
};
pub(crate) use string_cast::{bool_cast, string_cast, timestamp_cast};
pub(crate) use constants::{CAST_FLOAT, CAST_INT};

use err_handle::{eval_simple_fn};
