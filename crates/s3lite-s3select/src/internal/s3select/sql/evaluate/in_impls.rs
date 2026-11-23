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
use crate::internal::s3select::sql::evaluate::err_like::in_element_equals;

impl In {
pub(super) fn eval_in_node(&self, record: Option<&dyn Record>, lhs: &mut Value, table_alias: &str) -> Result<Box<Value>> {
        let rhs: Value = match self {
            In::Path(path) => *path.eval_node(record, table_alias)?,
            In::List(list) => *list.eval_node(record, table_alias)?,
        };

        // If RHS is array compare each element.
        if let ValueData::Array(elements) = rhs.value {
            // If we have an array we are on the wrong level.
            return Ok(from_bool(elements.into_iter().any(|element| in_element_equals(element, lhs.clone()))));
        }

        Ok(from_bool(in_element_equals(rhs, lhs.clone())))
    }
}
