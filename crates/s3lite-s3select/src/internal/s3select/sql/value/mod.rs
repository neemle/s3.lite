//! PORT OF go-src/internal/s3select/sql/value.go (964 lines)

#![warn(unused_must_use)]

mod err_float;
mod infer_compare;
mod value_data;
mod value;
mod value_compare_bytes;
mod cmp_op;
mod compare_operator;
mod arith_op;

pub(crate) use err_float::{
    err_arith_divide_by_zero, err_arith_invalid_operator, err_arith_mismatched_types,
    err_cmp_invalid_bool_operator, err_cmp_mismatched_types, format_float_g, from_array,
    from_bool, from_bytes, from_float, from_int, from_missing, from_null, from_string,
    from_timestamp, infer_type_for_arith_op, infer_types_for_cmp,
};
pub(crate) use infer_compare::{
    array_compare, bool_compare, float_arith_op, float_compare, infer_type_as_string,
    infer_type_as_timestamp, int_arith_op, int_compare, string_compare,
};
pub(crate) use value_data::ValueData;
pub use value::Value;
pub(crate) use cmp_op::CmpOp;
pub(crate) use compare_operator::CompareOperator;
pub(crate) use arith_op::ArithOp;

use err_float::{csv_array_string, marshal_array_json};
