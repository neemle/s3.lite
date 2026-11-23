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
use crate::internal::s3select::sql::funceval::constants::{CAST_FLOAT, CAST_INT};

pub(crate) fn err_unimplemented_cast() -> Error { anyhow!("This cast not yet implemented") }

pub(crate) fn err_non_string_trim_arg() -> Error { anyhow!("TRIM() received a non-string argument") }

pub(crate) fn err_non_timestamp_arg() -> Error { anyhow!("Expected a timestamp argument") }

// evalSimpleFn - the analysis of the statement checked the number of the arguments
pub(super) fn eval_simple_fn(func: SimpleFunc, mut arg_vals: Vec<Box<Value>>) -> Result<Box<Value>> {
    match func {
        SimpleFunc::Coalesce => coalesce(arg_vals),
        SimpleFunc::NullIf => {
            let v2 = arg_vals.remove(1);
            nullif(arg_vals.remove(0), v2)
        }
        SimpleFunc::CharLength | SimpleFunc::CharacterLength => charlen(&mut arg_vals[0]),
        SimpleFunc::Lower => lower_case(&mut arg_vals[0]),
        SimpleFunc::Upper => upper_case(&mut arg_vals[0]),
        // the analysis refused TO_STRING and TO_TIMESTAMP (they are not implemented)
        SimpleFunc::UtcNow | SimpleFunc::ToString | SimpleFunc::ToTimestamp => handle_utc_now(),
    }
}

pub(crate) fn coalesce(args: Vec<Box<Value>>) -> Result<Box<Value>> {
    for arg in args.into_iter() {
        if arg.is_null() {
            continue;
        }
        return Ok(arg);
    }
    Ok(from_null())
}

pub(crate) fn nullif(mut v1: Box<Value>, mut v2: Box<Value>) -> Result<Box<Value>> {
    // Handle Null cases
    if v1.is_null() || v2.is_null() {
        return Ok(v1);
    }

    infer_types_for_cmp(&mut v1, &mut v2)?;

    // Go returns the first value here whatever the values are (at least one is numeric, or not both are): the
    // comparison that follows in Go is never reached.
    Ok(v1)
}

pub(crate) fn charlen(value: &mut Value) -> Result<Box<Value>> {
    infer_type_as_string(value);
    let Some(text) = value.to_string() else {
        let error = anyhow!("CHAR_LENGTH/CHARACTER_LENGTH expects a string argument");
        return Err(err_incorrect_sql_function_argument_type(error).into());
    };
    Ok(from_int(text.chars().count() as i64))
}

pub(crate) fn lower_case(value: &mut Value) -> Result<Box<Value>> {
    infer_type_as_string(value);
    let Some(text) = value.to_string() else {
        let error = anyhow!("LOWER expects a string argument");
        return Err(err_incorrect_sql_function_argument_type(error).into());
    };
    Ok(from_string(&crate::internal::s3select::rawbytes::stand_ins_to_replacement(&text).to_lowercase()))
}

pub(crate) fn upper_case(value: &mut Value) -> Result<Box<Value>> {
    infer_type_as_string(value);
    let Some(text) = value.to_string() else {
        let error = anyhow!("UPPER expects a string argument");
        return Err(err_incorrect_sql_function_argument_type(error).into());
    };
    Ok(from_string(&crate::internal::s3select::rawbytes::stand_ins_to_replacement(&text).to_uppercase()))
}

pub(crate) fn handle_date_add(record: Option<&dyn Record>, func: &DateAddFunc, table_alias: &str) -> Result<Box<Value>> {
    let mut quantity = func.quantity.eval_node(record, table_alias)?;
    let _ = infer_type_for_arith_op(&mut quantity); // Go ignores the returned error
    let Some(qty) = quantity.to_float() else {
        return Err(anyhow!("QUANTITY must be a numeric argument to DATE_ADD()"));
    };

    let mut ts = func.timestamp.eval_node(record, table_alias)?;
    infer_type_as_timestamp(&mut ts)?;
    let Some(time) = ts.to_timestamp() else { return Err(anyhow!("DATE_ADD() expects a timestamp argument")) };

    date_add(func.date_part, qty, time)
}

pub(crate) fn handle_date_diff(record: Option<&dyn Record>, func: &DateDiffFunc, table_alias: &str) -> Result<Box<Value>> {
    let mut tval1 = func.timestamp1.eval_node(record, table_alias)?;
    infer_type_as_timestamp(&mut tval1)?;
    let Some(ts1) = tval1.to_timestamp() else {
        return Err(anyhow!("DATE_DIFF() expects two timestamp arguments"));
    };

    let mut tval2 = func.timestamp2.eval_node(record, table_alias)?;
    infer_type_as_timestamp(&mut tval2)?;
    let Some(ts2) = tval2.to_timestamp() else {
        return Err(anyhow!("DATE_DIFF() expects two timestamp arguments"));
    };

    Ok(date_diff(func.date_part, ts1, ts2))
}

pub(crate) fn handle_utc_now() -> Result<Box<Value>> {
    Ok(from_timestamp(Timestamp::now().fixed_offset()))
}

pub(crate) fn handle_sql_substring(record: Option<&dyn Record>, func: &SubstringFunc, table_alias: &str) -> Result<Box<Value>> {
    // Both forms `SUBSTRING('abc' FROM 2 FOR 1)` and
    // SUBSTRING('abc', 2, 1) are supported.

    // Evaluate the string argument
    let mut v1 = func.expr.eval_node(record, table_alias)?;
    infer_type_as_string(&mut v1);
    let Some(text) = v1.to_string() else {
        let error = anyhow!("Incorrect argument type passed to SUBSTRING");
        return Err(err_incorrect_sql_function_argument_type(error).into());
    };

    // Evaluate the FROM argument
    let mut v2 = func.start.eval_node(record, table_alias)?;
    let _ = infer_type_for_arith_op(&mut v2); // Go ignores the returned error
    let Some(start_idx) = v2.to_int() else {
        let error = anyhow!("Incorrect type for start index argument in SUBSTRING");
        return Err(err_incorrect_sql_function_argument_type(error).into());
    };

    let length = func.length.as_ref().map(|length| eval_substring_length(record, length, table_alias)).transpose()?;

    Ok(from_string(&eval_sql_substring(&text, start_idx, length)))
}

// evalSubstringLength evaluates the optional FOR argument of SUBSTRING.
fn eval_substring_length(record: Option<&dyn Record>, arg3: &Operand, table_alias: &str) -> Result<i64> {
    let mut v3 = arg3.eval_node(record, table_alias)?;
    let _ = infer_type_for_arith_op(&mut v3); // Go ignores the returned error
    let Some(length) = v3.to_int() else {
        let error = anyhow!("Incorrect type for length argument in SUBSTRING");
        return Err(err_incorrect_sql_function_argument_type(error).into());
    };
    if length < 0 {
        let error = anyhow!("Negative length argument in SUBSTRING");
        return Err(err_incorrect_sql_function_argument_type(error).into());
    }
    Ok(length)
}

pub(crate) fn handle_sql_trim(record: Option<&dyn Record>, func: &TrimFunc, table_alias: &str) -> Result<Box<Value>> {
    let mut chars = String::new();
    if let Some(trim_chars) = func.trim_chars.as_ref() {
        let mut chars_v = trim_chars.eval_node(record, table_alias)?;
        infer_type_as_string(&mut chars_v);
        chars = chars_v.to_string().ok_or_else(err_non_string_trim_arg)?;
    }

    let mut from_v = func.trim_from.eval_node(record, table_alias)?;
    infer_type_as_string(&mut from_v);
    let from = from_v.to_string().ok_or_else(err_non_string_trim_arg)?;

    let result = eval_sql_trim(func.trim_where, &chars, &from)?;
    Ok(from_string(&result))
}

pub(crate) fn handle_sql_extract(record: Option<&dyn Record>, func: &ExtractFunc, table_alias: &str) -> Result<Box<Value>> {
    let mut time_val = func.from.eval_node(record, table_alias)?;

    infer_type_as_timestamp(&mut time_val)?;

    let Some(time) = time_val.to_timestamp() else { return Err(err_non_timestamp_arg()) };

    Ok(extract(func.part, time))
}

pub(crate) fn err_unsupported_cast(from_type: &str, to_type: &str) -> Error {
    anyhow!("Cannot cast from {from_type} to {to_type}")
}

pub(crate) fn err_cast_failure(message: &str) -> Error {
    anyhow!("Error casting: {message}")
}

pub(crate) fn int_cast(value: &Value) -> Result<i64> {
    // This conversion truncates floating point numbers to
    // integer.
    let str_to_int = |text: &str| -> Option<i64> {
        if let Ok(i) = text.parse::<i64>() {
            return Some(i);
        }
        if let Ok(f) = text.parse::<f64>() {
            return Some(f as i64);
        }
        None
    };

    match &value.value {
        ValueData::Float64(x) => {
            // Truncate fractional part
            Ok(*x as i64)
        }
        ValueData::Int64(x) => Ok(*x),
        ValueData::String(x) => {
            // Parse as number, truncate floating point if
            // needed.
            // String might contain trimming spaces, which
            // needs to be trimmed.
            match str_to_int(x.trim()) {
                Some(res) => Ok(res),
                None => Err(err_cast_failure("could not parse as int")),
            }
        }
        ValueData::Bytes(x) => {
            // Parse as number, truncate floating point if
            // needed.
            // String might contain trimming spaces, which
            // needs to be trimmed.
            match str_to_int(String::from_utf8_lossy(x).trim()) {
                Some(res) => Ok(res),
                None => Err(err_cast_failure("could not parse as int")),
            }
        }

        _ => Err(err_unsupported_cast(&value.get_type_string(), CAST_INT)),
    }
}

pub(crate) fn float_cast(value: &Value) -> Result<f64> {
    match &value.value {
        ValueData::Float64(x) => Ok(*x),
        ValueData::Int64(x) => Ok(*x as f64),
        ValueData::String(x) => match x.trim().parse::<f64>() {
            Ok(f) => Ok(f),
            Err(_) => Err(err_cast_failure("could not parse as float")),
        },
        ValueData::Bytes(x) => match String::from_utf8_lossy(x).trim().parse::<f64>() {
            Ok(f) => Ok(f),
            Err(_) => Err(err_cast_failure("could not parse as float")),
        },
        _ => Err(err_unsupported_cast(&value.get_type_string(), CAST_FLOAT)),
    }
}
