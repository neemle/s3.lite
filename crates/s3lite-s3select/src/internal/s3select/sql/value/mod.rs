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

#[cfg(test)]
mod coercion_tests;

pub(crate) use err_float::{
    err_arith_mismatched_types, format_float_g, from_array,
    from_bool, from_bytes, from_float, from_int, from_missing, from_null, from_string,
    from_timestamp, infer_type_for_arith_op, infer_types_for_cmp,
};
pub(crate) use infer_compare::{
    infer_type_as_string,
    infer_type_as_timestamp,
};
pub(crate) use value_data::ValueData;
pub use value::Value;
pub(crate) use cmp_op::CmpOp;
pub(crate) use compare_operator::CompareOperator;
pub(crate) use arith_op::ArithOp;

