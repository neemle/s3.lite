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

impl LitValue {
// evalNode on a literal value is independent of the node being an
    // aggregation or a row function - it always returns a value.
    pub(super) fn eval_node(&self) -> Box<Value> {
        match self {
            // integers are the digits of a literal: never negative
            LitValue::Int(i) if *i < i64::MAX as f64 => from_int(*i as i64),
            LitValue::Int(i) => from_float(*i),
            LitValue::Float(f) => from_float(*f),
            LitValue::String(text) => from_string(text),
            LitValue::Boolean(flag) => from_bool(*flag),
            LitValue::Missing => from_missing(),
            LitValue::Null => from_null(),
        }
    }
}
