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
use crate::internal::s3select::sql::evaluate::err_like::truth_of;

impl AndCondition {
pub(crate) fn eval_node(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<Box<Value>> {
        if let [condition] = self.condition.as_slice() {
            // In this case, result does not have to be boolean
            return condition.eval_node(record, table_alias);
        }

        // Compute AND of conditions
        for ex in self.condition.iter() {
            if !truth_of(&*ex.eval_node(record, table_alias)?)? {
                return Ok(from_bool(false));
            }
        }
        Ok(from_bool(true))
    }
}
