use crate::internal::s3select::sql::analysis::err_invalid_keypath;
use crate::internal::s3select::sql::errors::err_like_invalid_inputs;
use crate::internal::s3select::sql::jsonpath::{PathNode, Shape, jsonpath_eval};
use crate::internal::s3select::sql::parser::{
    AliasedExpression, AndCondition, Between, Condition, ConditionOperand, ConditionRHS,
    Expression, In, JSONPath, JSONPathElement, Like, ListExpr, LitValue, MultOp, ObjectKey,
    Operand, PrimaryTerm, UnaryTerm,
};
use crate::internal::s3select::sql::record::{Fields, Record};
use crate::internal::s3select::sql::statement::BASE_TABLE_NAME;
use crate::internal::s3select::sql::stringfuncs::{RUNE_ZERO, eval_sql_like};
use crate::internal::s3select::sql::value::{
    CmpOp, Value, ValueData, err_arith_mismatched_types, from_array, from_bool, from_bytes,
    from_float, from_int, from_missing, from_null, from_string, infer_type_as_string,
    infer_type_for_arith_op, infer_types_for_cmp,
};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use crate::internal::s3select::sql::evaluate::constants::FLOAT_CMP_TOLERANCE;

pub(crate) fn err_expected_bool() -> Error { anyhow!("expected bool") }

pub(crate) fn err_like_non_str_arg() -> Error { anyhow!("LIKE clause requires string arguments") }

pub(crate) fn err_like_invalid_escape() -> Error { anyhow!("LIKE clause has invalid ESCAPE character") }

// the truth value of the result of a condition (an error if it is not a bool)
pub(super) fn truth_of(value: &Value) -> Result<bool> {
    value.to_bool().ok_or_else(err_expected_bool)
}

// the text of the value of a LIKE argument (an untyped value is a string); anything else is an error
pub(super) fn like_text(value: &mut Value) -> Result<String> {
    infer_type_as_string(value);
    value.to_string().ok_or_else(|| err_like_invalid_inputs(err_like_non_str_arg()).into())
}

// inElementEquals compares two values in terms of in-ness.
pub(super) fn in_element_equals(mut left: Value, mut right: Value) -> bool {
    // Convert if needed.
    let _ = infer_types_for_cmp(&mut left, &mut right); // Go ignores the returned error

    if left.equals(&right) {
        return true;
    }

    // If elements, compare each.
    if let (ValueData::Array(a_a), ValueData::Array(b_a)) = (&left.value, &right.value) {
        return a_a.len() == b_a.len() && a_a.iter().zip(b_a.iter()).all(|(x, y)| in_element_equals(x.clone(), y.clone()));
    }
    // Try as numbers
    match (left.to_float(), right.to_float()) {
        (Some(a_f), Some(b_f)) => (a_f - b_f).abs() < FLOAT_CMP_TOLERANCE,
        _ => false,
    }
}

// jsonToValue will convert the json value to an internal value.
pub(crate) fn json_to_value(node: PathNode) -> Box<Value> {
    match node.shape() {
        Shape::Object(kvs) => from_bytes(kvs.marshal_json()),
        Shape::Items(items) => from_array(items.into_iter().map(|item| *json_to_value(item)).collect()),
        Shape::Missing => from_missing(),
        Shape::Scalar(scalar) => json_scalar_to_value(&scalar),
    }
}

// jsonScalarToValue converts null and the scalar json types (string, numbers, bool).
fn json_scalar_to_value(scalar: &serde_json::Value) -> Box<Value> {
    match scalar {
        serde_json::Value::String(text) => from_string(text),
        serde_json::Value::Bool(flag) => from_bool(*flag),
        serde_json::Value::Number(number) => match number.as_i64() {
            Some(int) => from_int(int),
            None => from_float(number.as_f64().unwrap_or_default()),
        },
        _ => from_null(),
    }
}
