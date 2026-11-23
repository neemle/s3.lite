use crate::internal::s3select::sql::timestamp_text::{Time, format_sql_timestamp, parse_sql_timestamp};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use crate::internal::s3select::sql::value_contrib::timestamp_compare;
use crate::internal::s3select::sql::errors::err_invalid_data_type;
use crate::internal::s3select::sql::evaluate::FLOAT_CMP_TOLERANCE;
use crate::internal::s3select::sql::value::err_float::{err_arith_divide_by_zero, err_cmp_invalid_bool_operator};
use crate::internal::s3select::sql::value::value_data::ValueData;
use crate::internal::s3select::sql::value::value::Value;
use crate::internal::s3select::sql::value::cmp_op::CmpOp;
use crate::internal::s3select::sql::value::arith_op::ArithOp;

pub(crate) fn infer_type_as_timestamp(value: &mut Value) -> Result<()> {
    let text = match &value.value {
        ValueData::String(text) => text.clone(),
        ValueData::Bytes(_) => value.bytes_to_string(),
        _ => return Ok(()),
    };
    let time = parse_sql_timestamp(&text)?;
    value.set_timestamp(time);
    Ok(())
}

// inferTypeAsString is used to convert untyped values to string - it
// is called when the caller requires a string context to proceed.
pub(crate) fn infer_type_as_string(value: &mut Value) {
    if let ValueData::Bytes(_) = &value.value {
        let text = value.bytes_to_string();
        value.set_string(text);
    }
}

pub(crate) fn int_compare(op: CmpOp, left: i64, right: i64) -> bool {
    match op {
        CmpOp::Lt => left < right,
        CmpOp::Lte => left <= right,
        CmpOp::Gt => left > right,
        CmpOp::Gte => left >= right,
        CmpOp::Eq => left == right,
        CmpOp::Ineq => left != right,
    }
}

pub(crate) fn float_compare(op: CmpOp, left: f64, right: f64) -> bool {
    let diff = (left - right).abs();
    match op {
        CmpOp::Lt => left < right,
        CmpOp::Lte => left <= right,
        CmpOp::Gt => left > right,
        CmpOp::Gte => left >= right,
        CmpOp::Eq => diff < FLOAT_CMP_TOLERANCE,
        CmpOp::Ineq => diff > FLOAT_CMP_TOLERANCE,
    }
}

pub(crate) fn string_compare(op: CmpOp, left: &str, right: &str) -> bool {
    match op {
        CmpOp::Lt => left < right,
        CmpOp::Lte => left <= right,
        CmpOp::Gt => left > right,
        CmpOp::Gte => left >= right,
        CmpOp::Eq => left == right,
        CmpOp::Ineq => left != right,
    }
}

pub(crate) fn bool_compare(op: CmpOp, left: bool, right: bool) -> Result<bool> {
    match op {
        CmpOp::Eq => Ok(left == right),
        CmpOp::Ineq => Ok(left != right),
        _ => Err(err_cmp_invalid_bool_operator()),
    }
}

// elementCompare compares two array elements with `op`.
fn element_compare(op: CmpOp, left: &Value, right: &Value) -> Result<bool> {
    let mut left = left.clone();
    let mut right = right.clone();
    left.compare_cmp(op, &mut right)
}

pub(crate) fn array_compare(op: CmpOp, left: &[Value], right: &[Value]) -> Result<bool> {
    match op {
        CmpOp::Eq => {
            if left.len() != right.len() {
                return Ok(false);
            }
            for (left_item, right_item) in left.iter().zip(right.iter()) {
                if !element_compare(op, left_item, right_item)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        CmpOp::Ineq => {
            for (i, item) in left.iter().enumerate() {
                // Go indexes the right array by the position in the left one
                let Some(other) = right.get(i) else {
                    let message = format!("runtime error: index out of range [{i}] with length {}", right.len());
                    return Err(Error::new(crate::internal::s3select::GoPanic(message)));
                };
                if element_compare(op, item, other)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        _ => Err(err_cmp_invalid_bool_operator()),
    }
}

// Overflow errors are ignored.
pub(crate) fn int_arith_op(op: ArithOp, left: i64, right: i64) -> Result<i64> {
    match op {
        ArithOp::Plus => Ok(left.wrapping_add(right)),
        ArithOp::Minus => Ok(left.wrapping_sub(right)),
        ArithOp::Divide if right == 0 => Err(err_arith_divide_by_zero()),
        ArithOp::Divide => Ok(left.wrapping_div(right)),
        ArithOp::Multiply => Ok(left.wrapping_mul(right)),
        ArithOp::Modulo if right == 0 => Err(err_arith_divide_by_zero()),
        ArithOp::Modulo => Ok(left.wrapping_rem(right)),
    }
}

// Overflow errors are ignored.
pub(crate) fn float_arith_op(op: ArithOp, left: f64, right: f64) -> Result<f64> {
    match op {
        ArithOp::Plus => Ok(left + right),
        ArithOp::Minus => Ok(left - right),
        ArithOp::Divide if right == 0.0 => Err(err_arith_divide_by_zero()),
        ArithOp::Divide => Ok(left / right),
        ArithOp::Multiply => Ok(left * right),
        ArithOp::Modulo if right == 0.0 => Err(err_arith_divide_by_zero()),
        // math.Mod
        ArithOp::Modulo => Ok(left % right),
    }
}
