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
use crate::internal::s3select::sql::funceval::err_handle::{err_unimplemented_cast, float_cast, int_cast};
use crate::internal::s3select::sql::funceval::string_cast::{bool_cast, string_cast, timestamp_cast};

impl Expression {
pub(crate) fn cast_to(&self, record: Option<&dyn Record>, cast_type: CastType, table_alias: &str) -> Result<Box<Value>> {
        let value = self.eval_node(record, table_alias)?;

        match cast_type {
            CastType::Int => Ok(from_int(int_cast(&value)?)),
            CastType::Float => Ok(from_float(float_cast(&value)?)),
            CastType::String => Ok(from_string(&string_cast(&value)?)),
            CastType::Timestamp => Ok(from_timestamp(timestamp_cast(&value)?)),
            CastType::Bool => Ok(from_bool(bool_cast(&value)?)),
            CastType::Unimplemented => Err(err_unimplemented_cast()),
        }
    }
}
