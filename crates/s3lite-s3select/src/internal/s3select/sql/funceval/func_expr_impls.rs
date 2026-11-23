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
use crate::internal::s3select::sql::funceval::err_handle::{eval_simple_fn, handle_date_add, handle_date_diff, handle_sql_extract, handle_sql_substring, handle_sql_trim};

impl FuncExpr {
// evalNode of a function call: the aggregations return their result, the others are evaluated on the row
    pub(crate) fn eval_node(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<Box<Value>> {
        match self {
            FuncExpr::CountStar(count) | FuncExpr::Count(_, count) => Ok(from_int(*count.borrow())),
            FuncExpr::Aggregate(aggregate) => Ok(aggregate.get_aggregate()),
            // For all simple argument functions, we evaluate the arguments here
            FuncExpr::Simple(func, args) => {
                let mut arg_vals: Vec<Box<Value>> = Vec::with_capacity(args.len());
                for arg in args.iter() {
                    arg_vals.push(arg.eval_node(record, table_alias)?);
                }
                eval_simple_fn(*func, arg_vals)
            }
            // The functions that have phrase arguments
            FuncExpr::Cast(cast) => cast.expr.cast_to(record, cast.cast_type, table_alias),
            FuncExpr::Substring(substring) => handle_sql_substring(record, substring, table_alias),
            FuncExpr::Extract(extract) => handle_sql_extract(record, extract, table_alias),
            FuncExpr::Trim(trim) => handle_sql_trim(record, trim, table_alias),
            FuncExpr::DateAdd(date_add) => handle_date_add(record, date_add, table_alias),
            FuncExpr::DateDiff(date_diff) => handle_date_diff(record, date_diff, table_alias),
        }
    }
}
