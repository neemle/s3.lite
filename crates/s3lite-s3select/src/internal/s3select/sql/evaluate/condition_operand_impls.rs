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

impl ConditionOperand {
pub(crate) fn eval_node(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<Box<Value>> {
        let mut op_val = self.operand.eval_node(record, table_alias)?;

        // Need to evaluate the ConditionRHS
        match &self.condition_rhs {
            None => Ok(op_val),
            Some(ConditionRHS::Compare(compare)) => {
                let mut cmp_right = compare.operand.eval_node(record, table_alias)?;
                let matched = op_val.compare_op(compare.operator, &mut cmp_right)?;
                Ok(from_bool(matched))
            }
            Some(ConditionRHS::Between(between)) => between.eval_between_node(record, &mut op_val, table_alias),
            Some(ConditionRHS::Like(like)) => like.eval_like_node(record, &mut op_val, table_alias),
            Some(ConditionRHS::In(in_)) => in_.eval_in_node(record, &mut op_val, table_alias),
        }
    }
}
