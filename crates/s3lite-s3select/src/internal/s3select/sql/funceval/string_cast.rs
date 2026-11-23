use crate::internal::s3select::sql::value::{
    Value, ValueData, format_float_g,
};
use crate::prelude::Result;
use crate::internal::s3select::sql::timestamp_text::{Time, parse_sql_timestamp};
use crate::internal::s3select::sql::funceval::err_cast_failure;

pub(crate) fn string_cast(value: &Value) -> Result<String> {
    match &value.value {
        ValueData::Float64(x) => return Ok(format_float_g(*x)),
        ValueData::Int64(x) => return Ok(format!("{x}")),
        ValueData::String(x) => return Ok(x.clone()),
        ValueData::Bytes(x) => return Ok(String::from_utf8_lossy(x).into_owned()),
        ValueData::Bool(x) => return Ok(format!("{x}")),
        ValueData::Nil => {
            // FIXME: verify this case is correct
            return Ok("NULL".to_string());
        }
        _ => {}
    }
    // This does not happen
    Err(err_cast_failure(&format!("cannot cast {} to string type", value.get_type_string())))
}

pub(crate) fn timestamp_cast(value: &Value) -> Result<Time> {
    match &value.value {
        ValueData::String(x) => parse_sql_timestamp(x),
        ValueData::Bytes(x) => parse_sql_timestamp(&String::from_utf8_lossy(x)),
        ValueData::Time(x) => Ok(*x),
        _ => Err(err_cast_failure(&format!("cannot cast {} to Timestamp type", value.get_type_string()))),
    }
}

pub(crate) fn bool_cast(value: &Value) -> Result<bool> {
    let s_to_b = |text: &str| -> Result<bool> {
        match text {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(err_cast_failure("cannot cast to Bool")),
        }
    };
    match &value.value {
        ValueData::Bool(x) => Ok(*x),
        ValueData::String(x) => s_to_b(&x.to_lowercase()),
        ValueData::Bytes(x) => s_to_b(&String::from_utf8_lossy(x).to_lowercase()),
        _ => Err(err_cast_failure("cannot cast %v to Bool")),
    }
}
