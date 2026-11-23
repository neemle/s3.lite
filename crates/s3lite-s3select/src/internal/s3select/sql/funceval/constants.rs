use s3lite_time::Timestamp;
use crate::internal::s3select::sql::errors::err_incorrect_sql_function_argument_type;
use crate::internal::s3select::sql::parser::{
    CastType, DateAddFunc, DateDiffFunc, Expression, ExtractFunc, FuncExpr, Operand, SimpleFunc,
    SubstringFunc, TrimFunc,
};
use crate::internal::s3select::sql::record::Record;
use crate::internal::s3select::sql::stringfuncs::{eval_sql_substring, eval_sql_trim};
use crate::internal::s3select::sql::timestampfuncs::{date_add, date_diff, extract};
use crate::internal::s3select::sql::value::{
    Value, ValueData, format_float_g, from_bool, from_float, from_int, from_null, from_string,
    from_timestamp, infer_type_as_string, infer_type_as_timestamp, infer_type_for_arith_op,
    infer_types_for_cmp,
};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use crate::internal::s3select::sql::timestamp_text::{Time, parse_sql_timestamp};

// Allowed cast types
pub(crate) const CAST_INT: &str = "INT";

pub(crate) const CAST_FLOAT: &str = "FLOAT";
